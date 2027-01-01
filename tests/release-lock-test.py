#!/usr/bin/env python3
"""只用临时的模拟 GitHub Release 和测试程序验证锁定，不访问网络或 Docker。"""
import hashlib
import io
import json
import os
from pathlib import Path
import subprocess
import tarfile
import tempfile
import unittest
import zipfile

SCRIPT = Path(__file__).resolve().parents[1] / "scripts/release-lock.sh"
CORE, UI = "a" * 40, "b" * 40
ARCHES = ("amd64", "arm64", "armv7", "i386")
CORE_TAG, UI_TAG = "v1.37.0-superng6.5", "2.3.1"

def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


class ReleaseLockTest(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.root = Path(temporary.name)
        (self.root / "bin").mkdir()
        (self.root / "assets").mkdir()
        (self.root / "work").mkdir()
        self.env = dict(os.environ, FIXTURE=str(self.root),
                        PATH=str(self.root / "bin") + os.pathsep + os.environ["PATH"])
        self.env.pop("RELEASE_LOCK", None)
        mock = self.root / "bin" / "curl"
        mock.write_text("""#!/bin/bash
set -eu
printf '%s\\n' "${@: -1}" >> "$FIXTURE/requests"
case "${@: -1}" in
  https://api.github.com/repos/SuperNG6/aria2/releases/*) cat "$FIXTURE/core.json" ;;
  https://api.github.com/repos/SuperNG6/AriaNg/releases/*) cat "$FIXTURE/ui.json" ;;
  https://github.com/SuperNG6/*/releases/download/*) cp "$FIXTURE/assets/${4##*/}" "$3" ;;
  *) exit 99 ;;
esac
""")
        # curl 的下载参数为 -fsSL -o filename URL，URL 文件名与输出名一致。
        mock.chmod(0o755)
        mock = self.root / "bin" / "git"
        mock.write_text("""#!/bin/bash
set -eu
case "$3" in
  */aria2.git) printf '%s\\t%s\\n' '""" + "c" * 40 + """' "$4"; printf '%s\\t%s\\n' '""" + CORE + """' "$5" ;;
  */AriaNg.git) printf '%s\\t%s\\n' '""" + UI + """' "$4" ;;
  *) exit 98 ;;
esac
""")
        mock.chmod(0o755)
        self.make_assets()

    def make_assets(self, *, bad_commit=False, bad_target=False, bad_binary=False,
                    bad_sums=False, bad_ui=False, bad_core=False):
        assets = self.root / "assets"
        lines = []
        for arch in ARCHES:
            binary = b'#!/bin/sh\ncase "$*" in *version*) echo "BitTorrent File Filter";; *) echo "--bt-min-file-size= --bt-remove-unselected-file-immediately --bt-tracker-proxy= --retry-on-unknown";; esac\n'
            if bad_core:
                binary = b'#!/bin/sh\necho "old core"\n'
            info = dict(commit=UI if bad_commit else CORE,
                        target="linux-other" if bad_target else f"linux-{arch}",
                        aria2c_sha256="d" * 64 if bad_binary else hashlib.sha256(binary).hexdigest())
            file = assets / f"aria2-linux-{arch}.tar.gz"
            with tarfile.open(file, "w:gz") as archive:
                for name, data in (("./aria2c", binary), ("./build-info.json", json.dumps(info).encode())):
                    member = tarfile.TarInfo(name)
                    member.size = len(data)
                    archive.addfile(member, io.BytesIO(data))
            lines.append(("e" * 64 if bad_sums else digest(file)) + "  " + file.name)
        (assets / "SHA256SUMS").write_text("\n".join(lines) + "\n")
        ui = assets / f"AriaNg-{UI_TAG}-AllInOne.zip"
        with zipfile.ZipFile(ui, "w") as archive:
            archive.writestr("index.html", "old UI" if bad_ui else "BitTorrent File Filter bt-min-file-size")
        for group, tag, files in (
            ("core", CORE_TAG, [assets / "SHA256SUMS", *sorted(assets.glob("*.tar.gz"))]),
            ("ui", UI_TAG, [ui]),
        ):
            release = dict(tag_name=tag, draft=False, prerelease=False,
                           assets=[dict(name=file.name, state="uploaded", digest="sha256:" + digest(file))
                                   for file in files])
            (self.root / f"{group}.json").write_text(json.dumps(release))

    def command(self, *args, lock=None):
        env = self.env.copy()
        if lock is not None:
            env["RELEASE_LOCK"] = lock
        return subprocess.run(["bash", str(SCRIPT), *args], cwd=self.root / "work", env=env,
                              capture_output=True, text=True, check=False)

    def prepare(self, *args):
        result = self.command("prepare", *args)
        self.assertEqual(result.returncode, 0, result.stderr)
        return result.stdout.strip()

    def test_pinned_pair_all_platforms(self):
        lock = self.prepare(CORE_TAG, CORE, UI_TAG, UI)
        data = json.loads(lock)
        self.assertEqual(data["core"]["commit"], CORE)  # 附注 tag 取 peeled commit
        self.assertEqual(data["ui"]["commit"], UI)
        self.assertEqual(len(data["core"]["assets"]), 5)
        for arch in ARCHES:
            result = self.command("fetch", arch, lock=lock)
            self.assertEqual(result.returncode, 0, result.stderr)
            self.assertEqual(json.loads((self.root / "work/release-lock.json").read_text()), data)
        requests = (self.root / "requests").read_text().splitlines()
        self.assertEqual(sum("api.github.com" in url for url in requests), 2)
        self.assertTrue(all("/latest" not in url for url in requests))

    def test_latest_only_locally(self):
        lock = json.loads(self.prepare())
        self.assertEqual(lock["core"]["tag"], CORE_TAG)
        self.assertEqual(lock["ui"]["tag"], UI_TAG)
        self.assertEqual((self.root / "requests").read_text().count("/releases/latest"), 2)

    def test_reject_incorrect_source_and_missing_inputs(self):
        for args in ((CORE_TAG, UI, UI_TAG, UI), (CORE_TAG, CORE, UI_TAG, CORE),
                     ("", CORE, UI_TAG, UI), (CORE_TAG,), ("../bad", CORE, UI_TAG, UI)):
            with self.subTest(args=args):
                self.assertNotEqual(self.command("prepare", *args).returncode, 0)

    def test_reject_bad_release_metadata(self):
        path = self.root / "core.json"
        original = json.loads(path.read_text())
        mutations = (
            lambda d: d["assets"].pop(),
            lambda d: d["assets"].append(d["assets"][0]),
            lambda d: d["assets"][0].update(digest=None),
            lambda d: d.update(prerelease=True),
            lambda d: d.update(tag_name="other"),
        )
        for mutate in mutations:
            with self.subTest(mutate=mutate):
                data = json.loads(json.dumps(original))
                mutate(data)
                path.write_text(json.dumps(data))
                self.assertNotEqual(self.command("prepare", CORE_TAG, CORE, UI_TAG, UI).returncode, 0)

    def test_reject_changed_asset_and_missing_lock(self):
        for name in ("aria2-linux-amd64.tar.gz", "SHA256SUMS", f"AriaNg-{UI_TAG}-AllInOne.zip"):
            with self.subTest(name=name):
                self.make_assets()
                lock = self.prepare()
                with (self.root / "assets" / name).open("ab") as file:
                    file.write(b"changed")
                self.assertNotEqual(self.command("fetch", "amd64", lock=lock).returncode, 0)
                self.assertFalse((self.root / "work" / "release-lock.json").exists())
        self.assertNotEqual(self.command("fetch", "amd64").returncode, 0)
        self.assertNotEqual(self.command("fetch", "amd64", lock="{}").returncode, 0)

    def test_reject_mismatched_artifact_contracts(self):
        for kind in ("bad_commit", "bad_target", "bad_binary", "bad_sums", "bad_ui", "bad_core"):
            with self.subTest(kind=kind):
                self.make_assets(**{kind: True})
                lock = self.prepare()
                self.assertNotEqual(self.command("fetch", "amd64", lock=lock).returncode, 0)
                self.assertFalse((self.root / "work" / "release-lock.json").exists())


if __name__ == "__main__":
    unittest.main()
