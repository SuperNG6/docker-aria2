#!/usr/bin/env python3
"""dev 制品核对与 GitHub 预发布。publish 是唯一具有 GitHub 写权限的入口。"""
import datetime as dt
import hashlib
import itertools
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import tempfile
import urllib.error
import urllib.parse
import urllib.request

REPO = "SuperNG6/docker-aria2"
REGISTRIES = ("superng6/aria2", "ghcr.io/superng6/aria2")
S6 = ("s6v2", "s6v3")
VARIANTS = ("standard", "a2b")
PLATFORMS = ("linux/amd64", "linux/arm64", "linux/arm/v7")
TARGETS = dict(zip(PLATFORMS, ("linux-amd64", "linux-arm64", "linux-armv7")))
COMBINATIONS = set(itertools.product(S6, VARIANTS, PLATFORMS))
GROUPS = set(itertools.product(S6, VARIANTS))
INDEX_TYPES = {"application/vnd.oci.image.index.v1+json",
               "application/vnd.docker.distribution.manifest.list.v2+json"}
IMAGE_TYPES = {"application/vnd.oci.image.manifest.v1+json",
               "application/vnd.docker.distribution.manifest.v2+json"}


def require(condition, message):
    if not condition:
        raise ValueError(message)


def checked(value, pattern, label):
    require(isinstance(value, str) and re.fullmatch(pattern, value), f"{label} 无效")
    return value


def digest(value):
    return checked(value, r"sha256:[0-9a-f]{64}", "digest")


def sha(value):
    return checked(value, r"[0-9a-f]{40}", "源码 SHA")


def checksum(value):
    return checked(value, r"[0-9a-f]{64}", "文件 SHA-256")


def version(value):
    return checked(value, r"[A-Za-z0-9][A-Za-z0-9._+-]{0,127}", "版本")


def number(value):
    return checked(value, r"[1-9][0-9]*", "运行编号")


def context():
    return {"commit": sha(os.environ["GITHUB_SHA"]), "run_id": number(os.environ["GITHUB_RUN_ID"])}


def tag_for(s6, variant):
    return "dev-" + ("webui" if variant == "standard" else "aria2b") + ("-s6v3" if s6 == "s6v3" else "")


def platform_name(platform):
    os_name, arch, variant = (platform.get(k, "") for k in ("os", "architecture", "variant"))
    if os_name == "linux" and arch == "amd64" and variant in ("", "v1"):
        return "linux/amd64"
    if os_name == "linux" and arch == "arm64" and variant in ("", "v8"):
        return "linux/arm64"
    if (os_name, arch, variant) == ("linux", "arm", "v7"):
        return "linux/arm/v7"
    raise ValueError(f"不支持的镜像平台：{os_name}/{arch}/{variant}")


def manifest_map(info, direct_platform=None):
    """只忽略显式的 BuildKit attestation，不忽略其它未知、重复平台。"""
    root = digest(info["digest"])
    if info["mediaType"] in IMAGE_TYPES and direct_platform is not None:
        require("manifests" not in info, "单镜像描述不应包含镜像索引")
        return root, {direct_platform: root}
    require(info["mediaType"] in INDEX_TYPES, "必须是镜像索引")
    mapping, attestations = {}, []
    for child in info["manifests"]:
        child_hash = digest(child["digest"])
        platform = child["platform"]
        require(child["mediaType"] in IMAGE_TYPES, "索引中存在非镜像的条目")
        if (platform.get("os"), platform.get("architecture")) == ("unknown", "unknown"):
            annotations = child.get("annotations", {})
            require(annotations.get("vnd.docker.reference.type") == "attestation-manifest",
                    "未知非证明平台")
            reference = digest(annotations.get("vnd.docker.reference.digest"))
            require(reference != child_hash, "证明不能指向自身")
            attestations.append(reference)
            continue
        name = platform_name(platform)
        require(name not in mapping, f"重复的运行平台 {name}")
        mapping[name] = child_hash
    require(all(a in mapping.values() for a in attestations), "存在未对应运行平台的证明")
    require(mapping, "没有运行平台")
    return root, mapping


def run_text(*cmd):
    return subprocess.check_output(cmd, text=True).strip()


def stamp(text, prefix):
    values = [line[len(prefix):] for line in text.splitlines() if line.startswith(prefix)]
    require(len(values) == 1, f"镜像缺少或重复 {prefix} 版本戳")
    return version(values[0])


def capture_smoke():
    s6, variant, platform, image, container = (os.environ[k] for k in
        ("S6_VERSION", "VARIANT", "PLATFORM", "IMAGE", "SMOKE_NAME"))
    require((s6, variant, platform) in COMBINATIONS, "无效 smoke 矩阵")
    source = digest(image.removeprefix(REGISTRIES[1] + "@"))
    info = json.loads(run_text("docker", "buildx", "imagetools", "inspect", image,
                               "--format", "{{json .Manifest}}"))
    root, mapping = manifest_map(info, platform)
    require(root == source and set(mapping) == {platform}, "smoke 源 digest 与实际索引不符")

    def read(path):
        return run_text("docker", "exec", container, "cat", path)

    def file_hash(path):
        return checksum(run_text("docker", "exec", container, "sha256sum", path).split()[0])

    core = json.loads(read("/aria2/build-info.json"))
    require(core["target"] == TARGETS[platform], "核心 build-info 架构与 smoke 矩阵不同")
    stamps = read("/aria2/build-date")
    a2b = None
    if variant == "a2b":
        a2b = {"tag": stamp(stamps, "docker-aria2b-"), "sha256": file_hash("/usr/local/bin/aria2b")}
    else:
        require(not any(line.startswith("docker-aria2b-") for line in stamps.splitlines()),
                "standard 镜像不应带 aria2b 版本戳")
    return dict(context(), s6=s6, variant=variant, platform=platform, source_digest=source,
                image_digest=mapping[platform], core={"tag": version(read("/aria2/core.version")),
                "commit": sha(core["commit"]), "sha256": checksum(core["aria2c_sha256"])},
                ui={"tag": stamp(stamps, "docker-ariang-"), "sha256": file_hash("/www/index.html")},
                a2b=a2b)


def validate_smokes(rows, ctx):
    seen = {}
    for row in rows:
        key = tuple(row[k] for k in ("s6", "variant", "platform"))
        require(key in COMBINATIONS and key not in seen, f"重复或未知 smoke 矩阵 {key}")
        require(all(row[k] == v for k, v in ctx.items()), "smoke 来自其他提交或运行")
        for field in ("source_digest", "image_digest"):
            digest(row[field])
        version(row["core"]["tag"])
        sha(row["core"]["commit"])
        checksum(row["core"]["sha256"])
        version(row["ui"]["tag"])
        checksum(row["ui"]["sha256"])
        if row["variant"] == "a2b":
            version(row["a2b"]["tag"])
            checksum(row["a2b"]["sha256"])
        else:
            require(row["a2b"] is None, "standard 镜像不应有 aria2b")
        seen[key] = row
    require(set(seen) == COMBINATIONS, "smoke 必须覆盖全部 12 组矩阵")
    rows = [seen[k] for k in sorted(seen)]
    require(len({(r["core"]["tag"], r["core"]["commit"]) for r in rows}) == 1, "核心版本或提交不一致")
    require(len({(r["ui"]["tag"], r["ui"]["sha256"]) for r in rows}) == 1, "AriaNg 版本或内容不一致")
    require(len({r["a2b"]["tag"] for r in rows if r["a2b"]}) == 1, "aria2b 版本不一致")
    for p in PLATFORMS:
        require(len({r["core"]["sha256"] for r in rows if r["platform"] == p}) == 1, f"{p} 核心二进制不一致")
        require(len({r["a2b"]["sha256"] for r in rows if r["platform"] == p and r["a2b"]}) == 1,
                f"{p} 的 aria2b 二进制不一致")
    for s6, variant in GROUPS:
        group = group_rows(rows, s6, variant)
        for field in ("source_digest", "image_digest"):
            require(len({r[field] for r in group.values()}) == len(PLATFORMS), f"{field} 重复")
    return rows


def group_rows(rows, s6, variant):
    require((s6, variant) in GROUPS, "无效镜像变体")
    return {r["platform"]: r for r in rows if (r["s6"], r["variant"]) == (s6, variant)}


def manifest_record(rows, s6, variant, manifests, ctx):
    expected = {k: r["image_digest"] for k, r in group_rows(rows, s6, variant).items()}
    require(set(manifests) == set(REGISTRIES), "必须提供两个 registry 的索引")
    registries = {}
    for registry, info in manifests.items():
        root, found = manifest_map(info)
        require(found == expected, f"{registry}:{tag_for(s6, variant)} 未精确包含三架构 smoke 制品")
        registries[registry] = {"digest": root, "platforms": found}
    return dict(ctx, s6=s6, variant=variant, tag=tag_for(s6, variant),
                manifests=manifests, registries=registries)


def validate_merges(rows, records, ctx):
    verified = {}
    for record in records:
        key = record["s6"], record["variant"]
        require(key in GROUPS and key not in verified, "重复或未知 manifest 矩阵")
        actual = manifest_record(rows, *key, record["manifests"], ctx)
        require(record == actual, "manifest 记录与已验证制品不一致")
        verified[key] = actual
    require(set(verified) == GROUPS, "必须有全部四组已检查 manifest")
    return [verified[k] for k in sorted(verified)]


def release_tag(created_at, run_number):
    date = dt.datetime.strptime(created_at, "%Y-%m-%dT%H:%M:%SZ").strftime("%Y%m%d")
    return f"dev-{date}-r{number(run_number)}"


def release_notes(rows, merges, tag, ctx, run_number):
    core, ui = rows[0]["core"], rows[0]["ui"]
    a2b = next(r["a2b"] for r in rows if r["a2b"])
    base = (f"## Docker Aria2 开发预发布 {tag}\n\n"
            f"- 本次源码：[{ctx['commit']}](https://github.com/{REPO}/commit/{ctx['commit']})\n"
            f"- [Actions #{run_number}](https://github.com/{REPO}/actions/runs/{ctx['run_id']})\n"
            f"- 下载核心：[{core['tag']}](https://github.com/SuperNG6/aria2/releases/tag/{core['tag']})"
            f"（提交 {core['commit']}）\n"
            f"- AriaNg：[{ui['tag']}](https://github.com/SuperNG6/AriaNg/releases/tag/{ui['tag']})\n"
            f"- aria2b：[{a2b['tag']}](https://github.com/SuperNG6/aria2b/releases/tag/{a2b['tag']})（仅 a2b 版）\n\n"
            "## 镜像与拉取\n\n"
            "四种开发版标签均已发布；本工作流不更新稳定版 latest / a2b-latest 及其 s6v3 标签。\n"
            "浮动 dev 标签以后会更新；下列索引摘要对应本次成功构建，可将表中的摘要引用直接用于 docker pull 或 Compose image（以 registry 仍保留制品为前提）。\n\n"
            "| 开发镜像标签 | 本次 Docker Hub 镜像 | 本次 GHCR 镜像 |\n"
            "| --- | --- | --- |\n")
    for record in merges:
        refs = [f"{repo}@{record['registries'][repo]['digest']}" for repo in REGISTRIES]
        base += f"| {record['tag']} | `{refs[0]}` | `{refs[1]}` |\n"
    base += ("\n## 验证范围\n\n"
             "- 12 组构建和 smoke 检查通过，amd64 运行完整容器行为回归；ARM 通过 QEMU 验证服务与版本，不等同于原生 ARM 完整回归。\n"
             "- 四组镜像在两个 registry 的实际索引均精确匹配已测试的 amd64、arm64、arm/v7 子镜像。\n"
             "- 上游仍使用各自 latest 正式 Release；各架构实测版本和内容一致才生成预发布。\n"
             "- 参见[更新记录](https://github.com/" + REPO + "/blob/" + ctx["commit"]
             + "/CHANGELOG.md)及[配置指南](https://github.com/" + REPO + "/blob/" + ctx["commit"]
             + "/docs/configuration.md)。\n")
    payload = {"tag": tag, "context": ctx, "smoke": rows,
               "merges": [{k: r[k] for k in ("tag", "registries")} for r in merges]}
    finger = hashlib.sha256(json.dumps(payload, sort_keys=True, separators=(",", ":")).encode()).hexdigest()
    return base + f"\n<!-- docker-aria2-dev-provenance: sha256:{finger} -->"


def github_api(path, method="GET", data=None):
    request = urllib.request.Request("https://api.github.com/repos/" + REPO + "/" + path,
        method=method, data=None if data is None else json.dumps(data).encode(),
        headers={"Authorization": "Bearer " + os.environ["GH_TOKEN"],
                 "Accept": "application/vnd.github+json", "Content-Type": "application/json",
                 "X-GitHub-Api-Version": "2022-11-28"})
    try:
        with urllib.request.urlopen(request, timeout=30) as response:
            return json.load(response)
    except urllib.error.HTTPError as exc:
        if exc.code == 404 and method == "GET":
            return None
        raise


def resolve_tag(tag, api):
    ref = api("git/ref/tags/" + urllib.parse.quote(tag, safe=""))
    if ref is None:
        return None
    obj = ref["object"]
    for _ in range(8):
        if obj["type"] == "commit":
            return sha(obj["sha"])
        require(obj["type"] == "tag", "已有 tag 不是提交")
        obj = api("git/tags/" + sha(obj["sha"]))["object"]
    raise ValueError("tag 嵌套层数异常")


def check_existing(release, tag, commit, notes, api):
    if release is None:
        return False
    require(resolve_tag(tag, api) == commit and release["tag_name"] == tag and
            release["prerelease"] is True and release["draft"] is False, "已有 Release 类型或 Git tag 不匹配")
    body = release["body"].rstrip("\n")
    require(body == notes or body.startswith(notes + "\n\n"), "已有预发布的制品或说明不同；拒绝覆盖")
    print(f"已存在且匹配：{release['html_url']}")
    return True


def previous_note(tag, commit, run_number, api):
    # 只比较可核实的较早 dev 预发布及其真实祖先，不使用旧正式 Release。
    try:
        data = api("releases?per_page=100")
        require(isinstance(data, list), "无法读取历史 Release")
        candidates = []
        for r in data:
            matched = re.fullmatch(r"dev-[0-9]{8}-r([1-9][0-9]*)", r["tag_name"])
            if matched and r["prerelease"] and not r["draft"] and int(matched[1]) < int(run_number):
                candidates.append((int(matched[1]), r["tag_name"]))
        for _, previous in sorted(candidates, reverse=True):
            prev_sha = resolve_tag(previous, api)
            if prev_sha is None:
                continue
            compared = api(f"compare/{prev_sha}...{commit}?per_page=1")
            if compared and compared["merge_base_commit"]["sha"] == prev_sha and compared["behind_by"] == 0:
                return (f"\n\n## 与上一可比较开发预发布的差异\n\n"
                        f"[{previous} → {tag}](https://github.com/{REPO}/compare/{prev_sha}...{commit})"
                        f"，新增 {int(compared['ahead_by'])} 个提交；仅比较源码，不代表上游制品未变化。")
    except (OSError, ValueError, TypeError, KeyError) as exc:
        print(f"历史比较不可用：{type(exc).__name__}", file=sys.stderr)
    return "\n\n未找到可核实且是本次源码祖先的旧开发预发布；不与旧正式版混作比较。"


def publish(tag, commit, notes, run_number, api=github_api, runner=subprocess.run):
    path = "releases/tags/" + urllib.parse.quote(tag, safe="")
    if check_existing(api(path), tag, commit, notes, api):
        return
    actual = resolve_tag(tag, api)
    if actual is None:
        # 原子创建精确 SHA 的 tag；网络不确定或遇到竞争时先查回，绝不移动 tag。
        try:
            api("git/refs", "POST", {"ref": "refs/tags/" + tag, "sha": commit})
        except OSError:
            if resolve_tag(tag, api) != commit:
                raise
        actual = resolve_tag(tag, api)
    require(actual == commit, "已有 tag 指向其他提交；拒绝覆盖")
    text = notes + previous_note(tag, commit, run_number, api)
    with tempfile.TemporaryDirectory() as tmp:
        file = Path(tmp) / "notes.md"
        file.write_text(text + "\n", encoding="utf-8")
        result = runner(["gh", "release", "create", tag, "--repo", REPO, "--verify-tag",
                         "--target", commit, "--prerelease", "--latest=false",
                         "--title", f"Docker Aria2 开发预发布 {tag}", "--notes-file", str(file)], check=False)
    # CLI 结果未知也先核对原 Release，不盲重试或覆盖。
    if not check_existing(api(path), tag, commit, notes, api):
        raise ValueError(f"未确认 GitHub 预发布，gh 状态={result.returncode}")


def read_json(path):
    return json.loads(Path(path).read_text(encoding="utf-8"))


def emit(data):
    print(json.dumps(data, ensure_ascii=False, sort_keys=True))


def main(argv):
    ctx = context()
    action, *args = argv
    if action == "smoke" and not args:
        emit(capture_smoke())
    elif action == "verify-smoke" and len(args) == 1:
        emit(validate_smokes([read_json(p) for p in Path(args[0]).glob("*.json")], ctx))
    elif action == "sources" and len(args) == 3:
        rows = validate_smokes(read_json(args[0]), ctx)
        group = group_rows(rows, args[1], args[2])
        for platform in PLATFORMS:
            print(group[platform]["source_digest"])
    elif action == "manifest" and len(args) == 5:
        require(os.environ["DEV_TAG"] == tag_for(args[1], args[2]), "dev 标签和矩阵不一致")
        rows = validate_smokes(read_json(args[0]), ctx)
        emit(manifest_record(rows, args[1], args[2],
                             dict(zip(REGISTRIES, (read_json(args[3]), read_json(args[4])))), ctx))
    elif action == "publish" and len(args) == 3:
        require(os.environ["GITHUB_REPOSITORY"] == REPO and os.environ["GITHUB_REF"] == "refs/heads/dev"
                and os.environ["GITHUB_EVENT_NAME"] == "workflow_dispatch", "只允许 dev 手动发布")
        rows = validate_smokes(read_json(args[0]), ctx)
        merges = validate_merges(rows, [read_json(p) for p in Path(args[1]).glob("*.json")], ctx)
        run_number = number(os.environ["GITHUB_RUN_NUMBER"])
        tag = release_tag(args[2], run_number)
        publish(tag, ctx["commit"], release_notes(rows, merges, tag, ctx, run_number), run_number)
    else:
        raise ValueError("dev-release.py 入口参数错误")


if __name__ == "__main__":
    try:
        main(sys.argv[1:])
    except (ValueError, KeyError, TypeError, OSError, subprocess.CalledProcessError) as exc:
        print(f"开发预发布验证失败: {exc}", file=sys.stderr)
        sys.exit(1)
