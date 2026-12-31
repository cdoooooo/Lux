#!/usr/bin/env python3
"""End-to-end UDS smoke test for hexgate-organizer-templatenamer.

Launches the compiled plugin binary the same way pluginhost does:
  hexgate-organizer-templatenamer -socket <sock> -state-dir <dir> -watch-stdin
keeps stdin open, exercises health/manifest/instances/naming/actions/ui-assets over
Unix-domain-socket HTTP, verifies zip executable bit, and checks stdin-EOF exit.
"""

from __future__ import annotations

import http.client
import json
import os
import socket
import subprocess
import sys
import tempfile
import time
import zipfile
from pathlib import Path


class UnixHTTPConnection(http.client.HTTPConnection):
    def __init__(self, sock_path: str) -> None:
        super().__init__("localhost")
        self.sock_path = sock_path

    def connect(self) -> None:
        s = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
        s.settimeout(15)
        s.connect(self.sock_path)
        self.sock = s


def call(sock_path: str, method: str, path: str, body: dict | None = None) -> tuple[int, dict | str]:
    conn = UnixHTTPConnection(sock_path)
    try:
        payload = json.dumps(body).encode("utf-8") if body is not None else None
        headers = {"Content-Type": "application/json"} if payload is not None else {}
        conn.request(method, path, body=payload, headers=headers)
        resp = conn.getresponse()
        raw = resp.read().decode("utf-8")
        try:
            data = json.loads(raw)
        except json.JSONDecodeError:
            data = raw
        return resp.status, data
    finally:
        conn.close()


def wait_ready(sock_path: str, proc: subprocess.Popen, timeout_s: float = 15.0) -> None:
    deadline = time.time() + timeout_s
    while time.time() < deadline:
        if proc.poll() is not None:
            raise RuntimeError(f"plugin exited early with code {proc.returncode}")
        try:
            status, body = call(sock_path, "GET", "/v1/health")
            if status == 200 and isinstance(body, dict) and body.get("status") == "ok":
                return
        except OSError:
            pass
        time.sleep(0.1)
    raise RuntimeError("plugin did not become healthy within timeout")


def assert_safe_naming(rel_dir: str | None, file_name: str) -> None:
    assert file_name and "/" not in file_name and "\\" not in file_name and "\x00" not in file_name
    if rel_dir is not None:
        assert rel_dir and not rel_dir.startswith("/") and "\\" not in rel_dir
        for seg in rel_dir.split("/"):
            assert seg not in ("", ".", ".."), f"bad segment {seg} in {rel_dir}"


def main() -> int:
    crate_dir = Path(__file__).resolve().parent.parent
    binary = Path(os.environ.get("TN_BINARY", crate_dir / "target/release/hexgate-organizer-templatenamer"))
    assert binary.is_file(), f"binary not found: {binary}"

    with tempfile.TemporaryDirectory(prefix="tn-smoke-") as tmp:
        sock_path = str(Path(tmp) / "tn.sock")
        proc = subprocess.Popen(
            [str(binary), "-socket", sock_path, "-state-dir", tmp, "-watch-stdin"],
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
        )
        try:
            wait_ready(sock_path, proc)
            print("PASS health")

            status, manifest = call(sock_path, "GET", "/v1/manifest")
            assert status == 200 and isinstance(manifest, dict)
            assert manifest["id"] == "templatenamer"
            assert manifest["category"] == "organizer"
            assert manifest["api_version"] == "vfs.v1"
            assert manifest["ui_entry"]["entry_path"] == "index.html"
            action_ids = {a["id"] for a in manifest["actions"]}
            assert {"preview_name", "reset_templates"} <= action_ids
            print("PASS manifest")

            status, html = call(sock_path, "GET", "/v1/ui-assets/index.html")
            assert status == 200 and isinstance(html, str) and "hexgate-plugin-bridge" in html
            print("PASS ui-assets")

            custom_extra = {
                "tv_folder_template": "{title}",
                "tv_season_folder_template": "S{season:02}",
                "movie_folder_template": "{title} [{year}] {tmdb-{tmdb_id}}",
            }
            status, body = call(sock_path, "PUT", "/v1/instances/inst_smoke", {
                "id": "inst_smoke", "type": "templatenamer", "enabled": True, "extra": custom_extra
            })
            assert status == 200 and isinstance(body, dict) and body.get("ok") is True
            print("PASS put instance")

            movie_req = {
                "api_version": "organizer.naming/v1",
                "instance_id": "inst_smoke",
                "task_name": "smoke",
                "source_file_name": "Dune.Part.Two.2024.2160p.WEB-DL.TrueHD.7.1.x265-GRP.mkv",
                "media_type": "movie",
                "parsed": {
                    "kind": "movie", "title": "Dune Part Two", "year": 2024,
                    "resolution": "2160p", "source": "WEB-DL", "release_type": "",
                    "video_codec": "HEVC", "audio_codec": "TrueHD", "audio_channels": "7.1",
                    "release_group": "GRP", "ext": ".mkv",
                    "raw_name": "Dune.Part.Two.2024.2160p.WEB-DL.TrueHD.7.1.x265-GRP.mkv",
                },
                "tmdb": {"tmdb_id": 693134, "title": "沙丘2", "original_title": "Dune Part Two", "year": 2024},
                "default_rel_dir": "外语电影/沙丘2 (2024)",
                "default_file_name": "old.mkv",
                "default_category": "外语电影",
                "default_is_extra": False,
                "options": None,
            }
            status, resp = call(sock_path, "POST", "/v1/instances/inst_smoke/organizer/naming", movie_req)
            assert status == 200 and isinstance(resp, dict), f"naming failed: {status} {resp}"
            print("movie naming response:", json.dumps(resp, ensure_ascii=False))
            assert resp["rel_dir"] == "外语电影/沙丘2 [2024] {tmdb-693134}", resp
            assert resp["file_name"] == "Dune Part Two.2024.2160p.WEB-DL.HEVC.TrueHD.7.1-GRP.mkv", resp
            assert_safe_naming(resp.get("rel_dir"), resp["file_name"])

            tv_req = dict(movie_req)
            tv_req.update({
                "source_file_name": "Serenity.Flow.S01E03.1080p.NF.WEB-DL.x264.EAC3-XUEYUE.mkv",
                "media_type": "tv",
                "parsed": {
                    "kind": "tv", "title": "Serenity Flow", "year": 2026,
                    "season": 1, "episode": 3, "resolution": "1080p", "source": "NF",
                    "video_codec": "H.264", "audio_codec": "EAC3", "audio_channels": "5.1",
                    "release_group": "XUEYUE", "ext": ".mkv",
                    "raw_name": "Serenity.Flow.S01E03.1080p.NF.WEB-DL.x264.EAC3-XUEYUE.mkv",
                },
                "tmdb": {"tmdb_id": 251889, "title": "宁静之流", "original_title": "Serenity Flow", "year": 2026},
                "default_rel_dir": "国产剧/宁静之流 (2026)/Season 1",
                "default_file_name": "old.mp4",
            })
            status, tv_resp = call(sock_path, "POST", "/v1/instances/inst_smoke/organizer/naming", tv_req)
            assert status == 200 and isinstance(tv_resp, dict)
            print("tv naming response:", json.dumps(tv_resp, ensure_ascii=False))
            assert tv_resp["rel_dir"] == "国产剧/宁静之流/S01", tv_resp
            assert tv_resp["file_name"] == "Serenity Flow.S01E03.2026.1080p.NF.H.264.EAC3.5.1-XUEYUE.mkv", tv_resp
            assert_safe_naming(tv_resp.get("rel_dir"), tv_resp["file_name"])

            status, prev = call(sock_path, "POST", "/v1/instances/inst_smoke/actions/preview_name", {
                "params": {"templates": custom_extra, "media_type": "all"}
            })
            assert status == 200 and isinstance(prev, dict) and prev.get("ok") is True
            results = prev["data"]["results"]
            assert len(results) == 2, results
            for r in results:
                assert_safe_naming(r.get("rel_dir"), r["file_name"])
            print("PASS preview action")

            # Verify packaged zip exists and keeps executable permission on binary entry.
            dist_dir = crate_dir / "dist"
            zips = list(dist_dir.glob("templatenamer-*.zip"))
            if zips:
                with zipfile.ZipFile(zips[0]) as zf:
                    names = zf.namelist()
                    assert "hexgate-organizer-templatenamer" in names, names
                    assert "manifest.json" in names, names
                    info = zf.getinfo("hexgate-organizer-templatenamer")
                    mode = (info.external_attr >> 16) & 0xFFFF
                    assert mode & 0o111, f"zip binary missing exec bit: octal {oct(mode)}"
                    inner_manifest = json.loads(zf.read("manifest.json").decode("utf-8"))
                    assert inner_manifest["runtime"]["entrypoint"] == "hexgate-organizer-templatenamer"
                print("PASS zip package structure & exec permission")
        finally:
            if proc.poll() is None and proc.stdin is not None:
                proc.stdin.close()
            try:
                code = proc.wait(timeout=8)
            except subprocess.TimeoutExpired:
                proc.kill()
                raise RuntimeError("plugin did not exit after stdin EOF (-watch-stdin)")
        assert code == 0, f"unexpected exit code after stdin EOF: {code}"
        print("PASS clean exit on stdin EOF")
    print("ALL UDS SMOKE TESTS PASSED")
    return 0


if __name__ == "__main__":
    sys.exit(main())
