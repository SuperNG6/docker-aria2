#!/usr/bin/env python3
"""Actual isolated amd64 Docker image, actual bundled browser UI, local BT and same-volume restart.

Run only in the explicitly authorized disposable GitHub Actions job.
No registry push, no user data, no existing volumes. The host-network choice lets
the synthetic tracker and seeder on 127.0.0.1 serve the real container.
"""
import argparse
import base64
import hashlib
import json
import os
from pathlib import Path
import subprocess
import sys
import time
import urllib.parse
import urllib.request
import uuid

from playwright.sync_api import sync_playwright


def wait_for(predicate, seconds, label, pause=None):
    deadline = time.monotonic() + seconds
    last = None
    while time.monotonic() < deadline:
        try:
            value = predicate()
            if value:
                return value
        except (OSError, KeyError) as exc:
            last = exc
        if pause:
            pause()
        else:
            time.sleep(0.25)
    raise AssertionError(f"{label}: timeout ({last!r})")


def main():
    p = argparse.ArgumentParser()
    p.add_argument("--image", required=True)
    p.add_argument("--core-source", required=True)
    p.add_argument("--core-binary", required=True)
    p.add_argument("--browser", required=True)
    p.add_argument("--ui-file", help="Exact built AllInOne index.html, for container byte comparison")
    p.add_argument("--out", default="qa-results")
    a = p.parse_args()
    out = Path(a.out).resolve()
    out.mkdir(parents=True, exist_ok=True)
    binary = Path(a.core_binary).resolve()
    os.environ["ARIA2C"] = str(binary)
    sys.path.insert(0, str(Path(a.core_source).resolve() / "test"))
    import bt_file_selection_test as t
    # 300 KiB below threshold: 18 complete exclusively unwanted pieces.
    t.FILES["first"] = b"A" * (300 * 1024)
    raw = b"".join(t.FILES.values())
    t.INFO["files"] = [{"path": [name], "length": len(data)} for name, data in t.FILES.items()]
    t.INFO["pieces"] = b"".join(hashlib.sha1(raw[i:i+t.PIECE]).digest()
                                for i in range(0, len(raw), t.PIECE))
    fixture = t.FileSelectionTest()
    fixture.setUp()
    namespace = "history-ultra-qa-" + uuid.uuid4().hex[:12]
    config_vol, downloads_vol = namespace+"-config", namespace+"-downloads"
    key = "qa-" + uuid.uuid4().hex
    rpc_port, web_port, peer_port = t.unused_port(), t.unused_port(), t.unused_port()
    assert len({rpc_port, web_port, peer_port}) == 3
    rpc_url = f"http://127.0.0.1:{rpc_port}/jsonrpc"
    web_url = f"http://127.0.0.1:{web_port}/"
    made = []

    def docker(*args, timeout=120):
        return subprocess.check_output(["docker", *args], text=True, stderr=subprocess.STDOUT, timeout=timeout).strip()

    def inside(*args, timeout=30):
        return docker("exec", namespace, *args, timeout=timeout)

    def rpc(method, *params):
        body = json.dumps({"jsonrpc": "2.0", "id": 1, "method": "aria2."+method,
                           "params": ["token:"+key, *params]}).encode()
        response = json.load(urllib.request.urlopen(urllib.request.Request(
            rpc_url, data=body, headers={"Content-Type": "application/json"}), timeout=3))
        assert "error" not in response, (method, response)
        return response["result"]

    def ready():
        version = wait_for(lambda: rpc("getVersion"), 90, "container RPC")
        wait_for(lambda: urllib.request.urlopen(web_url, timeout=3).status == 200, 45, "container WebUI")
        return version

    def check_files():
        for name, data in t.FILES.items():
            path = "/downloads/collection/" + name
            if name == "first":
                inside("test", "!", "-e", path)
            else:
                assert inside("sha256sum", path).split()[0] == hashlib.sha256(data).hexdigest(), name

    def history(gid):
        return next((row for row in rpc("getDownloadHistory", {"limit": 50})["items"]
                     if row["gid"] == gid and row["status"] == "completed"), None)

    try:
        for vol in (config_vol, downloads_vol):
            docker("volume", "create", "--label", "history-ultra-qa="+namespace, vol)
            made.append(vol)
        docker("run", "-d", "--name", namespace, "--label", "history-ultra-qa="+namespace,
               "--network", "host", "-v", config_vol+":/config", "-v", downloads_vol+":/downloads",
               "-e", "SECRET="+key, "-e", "PORT="+str(rpc_port), "-e", "WEBUI_PORT="+str(web_port),
               "-e", "BTPORT="+str(peer_port), "-e", "UT=false", "-e", "RUT=false", "-e", "SMD=true",
               "-e", "WEBUI=true", "-e", "QUIET=false", "-e", "A2B=false", a.image)
        version = ready()
        assert {"BitTorrent File Filter", "Download History"} <= set(version["enabledFeatures"]), version
        assert rpc("getDownloadHistory", {"limit": 1})["items"] == []
        assert inside("sha256sum", "/usr/local/bin/aria2c").split()[0] == hashlib.sha256(binary.read_bytes()).hexdigest()
        if a.ui_file:
            assert inside("sha256sum", "/www/index.html").split()[0] == hashlib.sha256(Path(a.ui_file).read_bytes()).hexdigest()
        # Give the synthetic torrent only the local tracker. User data is never mounted.
        # Keep original default history path and terminal-only behavior.
        inside("sh", "-ec", "sed -i 's/^enable-dht=.*/enable-dht=false/;s/^enable-peer-exchange=.*/enable-peer-exchange=false/;s/^bt-enable-lpd=.*/bt-enable-lpd=false/' /config/aria2.conf; sed -i 's/^move-task=.*/move-task=false/;s/^remove-repeat-task=.*/remove-repeat-task=false/' /config/setting.conf")
        docker("restart", namespace)
        ready()
        assert rpc("getDownloadHistory", {"limit": 1})["items"] == []
        # This uses the actual AllInOne WebUI served by the temporary image.
        opts = {"language": "en", "theme": "light", "rpcHost": "127.0.0.1",
                "rpcPort": str(rpc_port), "protocol": "http", "httpMethod": "POST",
                "rpcInterface": "jsonrpc", "secret": base64.b64encode(key.encode()).decode(),
                "globalStatRefreshInterval": 1000, "downloadTaskRefreshInterval": 1000,
                "btFileFilterEnabled": True, "btFileFilterMinSizeMb": 1}
        digest = hashlib.sha1(t.encode(t.INFO)).hexdigest()
        magnet = "magnet:?xt=urn:btih:"+digest+"&tr="+urllib.parse.quote(fixture.url, safe="")
        errors = []
        with sync_playwright() as pw:
            browser = pw.chromium.launch(executable_path=a.browser, headless=True, args=["--no-sandbox"])
            context = browser.new_context(viewport={"width": 1280, "height": 850})
            context.add_init_script(script="localStorage.setItem('AriaNg.Options',"+json.dumps(json.dumps(opts))+");")
            page = context.new_page()
            page.on("pageerror", lambda e: errors.append(str(e)))
            page.route("**/*", lambda r: r.continue_() if r.request.url.startswith("http://127.0.0.1:") else r.abort())
            page.goto(web_url+"#!/new")
            form = "form[name='newTaskForm']"
            page.wait_for_function("""() => {let e=document.querySelector('form[name=newTaskForm]');return e && angular.element(e).scope().context.btFilterSupport?.native===true}""",
                                   timeout=30000)
            page.locator(".bt-file-filter-toggle input[type=checkbox]").check()
            page.locator(".bt-file-filter-size").fill("1")
            page.locator("textarea[name=urls]").fill(magnet)
            page.screenshot(path=str(out/"container-new-task.png"))
            # Playwright sync route handlers only progress while its event loop is
            # pumped. Do not block it with time.sleep after a click.
            submissions = []
            def capture_response(response):
                if response.url != rpc_url:
                    return
                try:
                    request = response.request.post_data_json
                    if isinstance(request, dict) and (request.get("method") == "aria2.addUri" or
                            (request.get("method") == "system.multicall" and "aria2.addUri" in json.dumps(request.get("params", [])))):
                        submissions.append({"response": response.json(), "status": response.status})
                except Exception as exc:
                    submissions.append({"capture_error": str(exc)})
            page.on("response", capture_response)
            page.locator(form+" button[type=submit]").click()
            try:
                parent = wait_for(lambda: next((x["gid"] for x in rpc("tellActive")), None),
                                  30, "magnet accepted", pause=lambda: page.wait_for_timeout(250))
            except AssertionError:
                page.screenshot(path=str(out/"container-submit-failure.png"))
                print("submit diagnostic", json.dumps(submissions), "active", rpc("tellActive"),
                      "waiting", rpc("tellWaiting", 0, 10), "errors", errors, flush=True)
                raise
            wait_for(lambda: any(parent in json.dumps(x.get("response", {}).get("result"))
                                 for x in submissions), 5, "browser RPC reply contains accepted magnet GID",
                     pause=lambda: page.wait_for_timeout(100))
            options = rpc("getOption", parent)
            assert options.get("bt-min-file-size") not in ("0", None) and options.get("pause-metadata") == "false", options
            assert not errors, errors
            browser.close()
            print("Chromium closed before any seeder exists", flush=True)
            # The browser is now completely closed; release the local, synthetic peer.
            fixture.seed()
            gid = wait_for(lambda: next(iter(rpc("tellStatus", parent).get("followedBy", [])), None),
                           90, "magnet metadata resolved")
            wait_for(lambda: rpc("tellStatus", gid)["status"] == "complete", 120, "native task completion")
            status = rpc("tellStatus", gid)
            assert [f["selected"] for f in status["files"]] == ["false", "true", "true"]
            bits = bytes.fromhex(status["bitfield"])
            exclusive = len(t.FILES["first"])//t.PIECE
            assert exclusive == 18
            received = sum(bool(bits[n//8] & (0x80 >> n%8)) for n in range(exclusive))
            assert received == 0, received
            check_files()
            row = wait_for(lambda: history(gid), 15, "history terminal record")
            detail = rpc("getDownloadHistoryDetail", row["id"], {})
            assert int(row["totalBytes"]) == sum(map(len, t.FILES.values()))
            assert int(row["selectedBytes"]) == len(t.FILES["middle"])+len(t.FILES["last"])
            assert [f["selected"] for f in detail["files"]] == ["false", "true", "true"]
            assert all(f["completedBytes"] == f["totalBytes"] for f in detail["files"] if f["selected"] == "true")
            assert not any(r["gid"] == parent for r in rpc("getDownloadHistory", {})["items"])
            # Reopen real AriaNg after restarting the same actual Docker config/download volumes.
            docker("restart", namespace)
            ready()
            same = wait_for(lambda: history(gid), 30, "persisted history after restart")
            assert same["id"] == row["id"], (row, same)
            assert rpc("getDownloadHistoryDetail", row["id"], {})["files"] == detail["files"]
            check_files()
            inside("test", "-f", "/config/download-history.db")
            browser = pw.chromium.launch(executable_path=a.browser, headless=True, args=["--no-sandbox"])
            context = browser.new_context(viewport={"width": 1280, "height": 850})
            opts["language"] = "zh_Hans"
            context.add_init_script(script="localStorage.setItem('AriaNg.Options',"+json.dumps(json.dumps(opts))+");")
            page = context.new_page()
            page.on("pageerror", lambda e: errors.append(str(e)))
            page.route("**/*", lambda r: r.continue_() if r.request.url.startswith("http://127.0.0.1:") else r.abort())
            page.goto(web_url+"#!/history")
            task = page.get_by_text("collection", exact=True)
            task.wait_for(timeout=30000)
            page.screenshot(path=str(out/"container-history-list.png"))
            task.click()
            page.get_by_text("collection/last", exact=True).wait_for(timeout=15000)
            assert page.get_by_text("已选择", exact=True).count() == 2
            assert page.get_by_text("未选择", exact=True).count() == 1
            page.screenshot(path=str(out/"container-history-detail.png"))
            assert not errors, errors
            browser.close()
        report = {"image": a.image, "native": True, "history": True,
                  "actual_container": True, "actual_bundled_ui": True,
                  "browser_closed_before_seed": True, "gid": gid,
                  "selected_sha256": {n: hashlib.sha256(t.FILES[n]).hexdigest() for n in ("middle", "last")},
                  "excluded_only_pieces": exclusive, "excluded_only_pieces_received": received,
                  "excluded_file_absent": True, "history_before_restart": row,
                  "same_history_id_after_restart": True, "logical_file_lengths_match": True,
                  "configured_database": "/config/download-history.db", "errors": errors}
        (out/"result.json").write_text(json.dumps(report, ensure_ascii=False, indent=2))
        print("PASS actual container browser → magnet → closed browser → filtered download → persisted history after restart", flush=True)
    except Exception:
        try:
            (out/"container.log").write_text(docker("logs", "--tail", "250", namespace))
        except subprocess.SubprocessError:
            pass
        raise
    finally:
        fixture.doCleanups()
        subprocess.run(["docker", "rm", "-f", namespace], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        for vol in made:
            subprocess.run(["docker", "volume", "rm", vol], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)


if __name__ == "__main__":
    main()
