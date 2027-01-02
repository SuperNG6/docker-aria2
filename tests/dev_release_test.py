#!/usr/bin/env python3
"""离线夹具：模拟已测试的 12 个镜像，以及两 registry 的实际 OCI 索引。无网络/写 GitHub。"""
import contextlib
from copy import deepcopy
import importlib.util
import io
import json
import os
import subprocess
import sys
import tempfile
from pathlib import Path
import types
import unittest
from unittest.mock import patch

SPEC = importlib.util.spec_from_file_location("dev_release", Path(__file__).resolve().parents[1] / ".github/dev-release.py")
release = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(release)
CTX = {"commit": "a" * 40, "run_id": "53123456789"}
TAG = "dev-20270102-r388"


def hash_of(i):
    return f"{i:064x}"


def dig(i):
    return "sha256:" + hash_of(i)


def smoke_rows():
    rows = []
    for i, (s6, variant, platform) in enumerate(sorted(release.COMBINATIONS), 1):
        p = release.PLATFORMS.index(platform)
        rows.append(dict(CTX, s6=s6, variant=variant, platform=platform,
                         source_digest=dig(i), image_digest=dig(i + 20),
                         core={"tag": "v1.37.0-superng6.5", "commit": "b" * 40, "sha256": hash_of(p + 100)},
                         ui={"tag": "2.3.1", "sha256": hash_of(110)},
                         a2b={"tag": "v3.0.1", "sha256": hash_of(p + 120)} if variant == "a2b" else None))
    return rows


def index_for(rows, s6, variant):
    descriptors = []
    for row in rows:
        if (row["s6"], row["variant"]) != (s6, variant):
            continue
        platform = dict(zip(("os", "architecture", "variant"), row["platform"].split("/")))
        if platform["architecture"] == "arm64":
            platform["variant"] = "v8"
        elif platform["architecture"] == "amd64":
            platform["variant"] = "v1"
        descriptors.append({"mediaType": "application/vnd.oci.image.manifest.v1+json",
                            "digest": row["image_digest"], "platform": platform})
        descriptors.append({"mediaType": "application/vnd.oci.image.manifest.v1+json",
                            "digest": dig(len(descriptors) + 200),
                            "platform": {"os": "unknown", "architecture": "unknown"},
                            "annotations": {"vnd.docker.reference.type": "attestation-manifest",
                                            "vnd.docker.reference.digest": row["image_digest"]}})
    return {"mediaType": "application/vnd.oci.image.index.v1+json", "digest": dig(299),
            "schemaVersion": 2, "manifests": descriptors}


def registry_data(rows, s6, variant):
    return {r: index_for(rows, s6, variant) for r in release.REGISTRIES}


class FixtureTest(unittest.TestCase):
    def setUp(self):
        self.rows = release.validate_smokes(smoke_rows(), CTX)

    def test_complete_matrix(self):
        self.assertEqual(len(self.rows), 12)
        self.assertEqual({r["ui"]["tag"] for r in self.rows}, {"2.3.1"})
        self.assertEqual(len(release.group_rows(self.rows, "s6v3", "standard")), 3)

    def test_reject_missing_duplicate_wrong_versions_and_digests(self):
        changes = (
            lambda r: r.pop(),
            lambda r: r.append(r[0]),
            lambda r: r[0].update(run_id="2"),
            lambda r: r[0].update(platform="linux/386"),
            lambda r: r[0].update(source_digest="bad"),
            lambda r: r[1].update(source_digest=r[0]["source_digest"]),
            lambda r: r[0]["core"].update(tag="v1"),
            lambda r: r[0]["core"].update(commit="e"*40),
            lambda r: r[0]["core"].update(sha256=hash_of(999)),
            lambda r: r[0]["ui"].update(tag="2.3.0"),
            lambda r: r[0]["ui"].update(sha256=hash_of(998)),
            lambda r: r[0]["a2b"].update(tag="v2"),
            lambda r: r[0]["a2b"].update(sha256=hash_of(997)),
            lambda r: r[3].update(a2b=r[0]["a2b"]),
        )
        for mutate in changes:
            rows = deepcopy(self.rows)
            mutate(rows)
            with self.subTest(mutate=mutate), self.assertRaises((ValueError, TypeError)):
                release.validate_smokes(rows, CTX)

    def test_manifest_attestations_and_cross_registry_validation(self):
        data = registry_data(self.rows, "s6v2", "a2b")
        r = release.manifest_record(self.rows, "s6v2", "a2b", data, CTX)
        for repo in release.REGISTRIES:
            self.assertEqual(set(r["registries"][repo]["platforms"]), set(release.PLATFORMS))
        first_registry = release.REGISTRIES[0]
        for mutate in (
            lambda d: d["manifests"].pop(0),
            lambda d: d["manifests"].append(d["manifests"][0]),
            lambda d: d["manifests"][0].update(digest=dig(300)),
            lambda d: d["manifests"][0]["platform"].update(os="windows"),
            lambda d: d["manifests"][1].pop("annotations"),
            lambda d: d["manifests"][1]["annotations"].update({"vnd.docker.reference.digest": dig(303)}),
            lambda d: d["manifests"][0].update(mediaType="wrong"),
            lambda d: d.update(digest="malformed"),
        ):
            bad = deepcopy(data)
            mutate(bad[first_registry])
            with self.subTest(mutate=mutate), self.assertRaises(ValueError):
                release.manifest_record(self.rows, "s6v2", "a2b", bad, CTX)

    def test_merge_matrix_and_notes(self):
        records = [release.manifest_record(self.rows, *g, registry_data(self.rows, *g), CTX)
                   for g in sorted(release.GROUPS)]
        good = release.validate_merges(self.rows, records, CTX)
        notes = release.release_notes(self.rows, good, TAG, CTX, "388")
        self.assertEqual(release.release_tag("2027-01-02T23:59:59Z", "388"), TAG)
        self.assertTrue(notes.startswith("## 📦 组件版本"))
        self.assertEqual(notes.count("@sha256:"), 8)
        self.assertLess(notes.index("<details>"), notes.index("@sha256:"))
        self.assertIn("</details>", notes)
        self.assertIn("dev-webui-s6v3", notes)
        self.assertIn("ghcr.io/superng6/aria2@" + dig(299), notes)
        self.assertIn(CTX["commit"], notes)
        self.assertEqual(release.release_notes(self.rows, good, TAG, CTX, "388"), notes)
        for bad in (records[:-1], records + [records[0]], [dict(records[0], run_id="10")] + records[1:]):
            with self.assertRaises(ValueError):
                release.validate_merges(self.rows, bad, CTX)
        modified = deepcopy(records)
        modified[0]["registries"][release.REGISTRIES[0]]["digest"] = dig(301)
        with self.assertRaises(ValueError):
            release.validate_merges(self.rows, modified, CTX)

    def test_cli_aggregates_workflow_artifacts(self):
        env = dict(os.environ, GITHUB_SHA=CTX["commit"], GITHUB_RUN_ID=CTX["run_id"], DEV_TAG="dev-webui")
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            smoke = root / "smoke"
            smoke.mkdir()
            for i, row in enumerate(self.rows):
                (smoke / f"smoke-{i}.json").write_text(json.dumps(row))

            def cli(*args):
                return subprocess.check_output([sys.executable, "-B", str(SPEC.origin), *map(str, args)],
                                               env=env, text=True)

            verified = root / "verified-smoke.json"
            verified.write_text(cli("verify-smoke", smoke))
            self.assertEqual(json.loads(verified.read_text()), self.rows)
            group = release.group_rows(self.rows, "s6v2", "standard")
            self.assertEqual(cli("sources", verified, "s6v2", "standard").splitlines(),
                             [group[p]["source_digest"] for p in release.PLATFORMS])
            hub, ghcr = root / "hub.json", root / "ghcr.json"
            actual = index_for(self.rows, "s6v2", "standard")
            hub.write_text(json.dumps(actual))
            ghcr.write_text(json.dumps(actual))
            record = json.loads(cli("manifest", verified, "s6v2", "standard", hub, ghcr))
            self.assertEqual(record["tag"], "dev-webui")
            self.assertEqual(record["registries"][release.REGISTRIES[0]]["digest"], dig(299))

    def test_smoke_collects_actual_runtime_files(self):
        env = {"GITHUB_SHA": CTX["commit"], "GITHUB_RUN_ID": CTX["run_id"],
               "S6_VERSION": "s6v2", "VARIANT": "a2b", "PLATFORM": "linux/amd64",
               "IMAGE": release.REGISTRIES[1] + "@" + dig(1), "SMOKE_NAME": "fixture"}
        info = {"mediaType": "application/vnd.oci.image.manifest.v1+json", "digest": dig(1)}

        def command(*args):
            if args[:3] == ("docker", "buildx", "imagetools"):
                return json.dumps(info)
            values = {
                "/aria2/build-info.json": json.dumps({"target": "linux-amd64", "commit": "b" * 40,
                                                     "aria2c_sha256": hash_of(101)}),
                "/aria2/core.version": "v1.37.0-superng6.5",
                "/aria2/build-date": "docker-aria2-2027-01-02\ndocker-ariang-2.3.1\ndocker-aria2b-v3.0.1",
                "/www/index.html": hash_of(110) + "  /www/index.html",
                "/usr/local/bin/aria2b": hash_of(120) + "  /usr/local/bin/aria2b",
            }
            return values[args[-1]]

        with patch.dict(os.environ, env), patch.object(release, "run_text", side_effect=command):
            actual = release.capture_smoke()
            self.assertEqual(actual["source_digest"], actual["image_digest"])
            self.assertEqual(actual["core"]["commit"], "b" * 40)
            self.assertEqual(actual["ui"]["sha256"], hash_of(110))
            self.assertEqual(actual["a2b"]["tag"], "v3.0.1")
            info["digest"] = dig(2)
            with self.assertRaises(ValueError):
                release.capture_smoke()


class FakeGitHub:
    def __init__(self):
        self.tag = None
        self.release = None
        self.posts = []
        self.creates = []
        self.history = []
        self.fail_create = False
        self.unknown_result = False

    def api(self, path, method="GET", data=None):
        if method == "POST":
            assert path == "git/refs"
            self.posts.append(data)
            self.tag = data["sha"]
            return {}
        if path == "git/ref/tags/" + TAG:
            return {"object": {"type": "commit", "sha": self.tag}} if self.tag else None
        if path == "releases/tags/" + TAG:
            return self.release
        if path == "releases?per_page=100":
            return self.history
        raise AssertionError(path)

    def runner(self, cmd, check):
        self.creates.append(cmd)
        assert check is False and self.tag == CTX["commit"]
        assert "--prerelease" in cmd and "--latest=false" in cmd and "--verify-tag" in cmd
        assert cmd[cmd.index("--target") + 1] == CTX["commit"]
        if not self.fail_create:
            self.release = {"tag_name": TAG, "prerelease": True, "draft": False,
                            "html_url": "https://example.test/release",
                            "body": Path(cmd[cmd.index("--notes-file") + 1]).read_text()}
        return types.SimpleNamespace(returncode=1 if self.fail_create or self.unknown_result else 0)


class PublishTest(unittest.TestCase):
    def setUp(self):
        self.fake = FakeGitHub()
        self.notes = "verified synthetic image digest tuple"

    def publish(self, notes=None):
        with contextlib.redirect_stdout(io.StringIO()):
            release.publish(TAG, CTX["commit"], self.notes if notes is None else notes, "388",
                            self.fake.api, self.fake.runner)

    def test_create_and_idempotent_retry(self):
        self.publish()
        self.publish()
        self.assertEqual(len(self.fake.posts), 1)
        self.assertEqual(len(self.fake.creates), 1)
        self.assertEqual(self.fake.release["body"].strip(), self.notes)
        with self.assertRaises(ValueError):
            self.publish("different verified digest")
        self.assertEqual(len(self.fake.creates), 1)

    def test_dispatch_copy_is_present_at_creation(self):
        title = "Docker Aria2 开发版｜下载历史"
        intro = "## 新功能\n\n重启后也能查询历史。\n\n## 体验优化\n\n保留 `/config`。"
        with patch.dict(os.environ, RELEASE_TITLE=title, RELEASE_NOTES=intro + "\n"):
            self.publish()
            cmd = self.fake.creates[0]
            self.assertEqual(cmd[cmd.index("--title") + 1], title)
            self.assertEqual(self.fake.release["body"], intro + "\n\n" + self.notes + "\n")
            self.publish()
            with self.assertRaises(ValueError):
                self.publish("different digest")
            self.assertEqual(len(self.fake.creates), 1)

    def test_conflicting_tag_and_release_refused(self):
        self.fake.tag = "f" * 40
        with self.assertRaises(ValueError):
            self.publish()
        self.assertFalse(self.fake.creates)
        self.fake.tag = CTX["commit"]
        self.fake.release = {"tag_name": TAG, "prerelease": False, "draft": False, "body": self.notes}
        with self.assertRaises(ValueError):
            self.publish()
        self.assertFalse(self.fake.creates)
        self.assertFalse(self.fake.posts)

    def test_orphan_tag_and_uncertain_release(self):
        self.fake.fail_create = True
        with self.assertRaises(ValueError):
            self.publish()
        self.assertEqual(len(self.fake.posts), 1)
        self.fake.fail_create = False
        self.fake.unknown_result = True
        self.publish()  # 服务端成功但 CLI 返回非零，通过读回确认
        self.assertEqual(len(self.fake.posts), 1)
        self.assertEqual(len(self.fake.creates), 2)
        self.publish()
        self.assertEqual(len(self.fake.creates), 2)

    def test_prior_release_requires_dev_ancestor(self):
        prev = "dev-20270101-r387"
        old_sha = "c" * 40
        record = {"tag_name": prev, "prerelease": True, "draft": False}
        stable = {"tag_name": "2026.12.31", "prerelease": False, "draft": False}
        ancestor = True

        def api(path):
            if path == "releases?per_page=100":
                return [stable, record]
            if path == "git/ref/tags/" + prev:
                return {"object": {"type": "commit", "sha": old_sha}}
            if path == f"compare/{old_sha}...{CTX['commit']}?per_page=1":
                return {"merge_base_commit": {"sha": old_sha if ancestor else "d"*40},
                        "behind_by": 0 if ancestor else 3, "ahead_by": 2}
            raise AssertionError(path)

        self.assertIn(f"{old_sha}...{CTX['commit']}", release.previous_note(TAG, CTX["commit"], "388", api))
        ancestor = False
        self.assertEqual("", release.previous_note(TAG, CTX["commit"], "388", api))


if __name__ == "__main__":
    unittest.main()
