"""Exercise safety commands on loopback, with private temporary state."""
from __future__ import annotations

import json
import os
import shlex
import tempfile
import unittest
from pathlib import Path
from unittest import mock

from iptime_cli.catalog import classify
from iptime_cli.fake_router import Handler, err
from test_regressions import run_cli, serve


class TestSafety(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.home = Path(temp.name)
        env = mock.patch.dict(os.environ, {"XDG_STATE_HOME": temp.name, "LANG": "en_US.UTF-8",
                                           "IPTIME_CONFIG": str(self.home / "no-config")})
        env.start()
        self.addCleanup(env.stop)
        self.server, self.host = serve()
        self.addCleanup(self.server.server_close)
        self.addCleanup(self.server.shutdown)

    def run_iptime(self, *args, expected=0):
        code, out, stderr = run_cli(["--host", self.host, "--user", "admin", *args])
        self.assertEqual(code, expected, (out, stderr))
        return out, stderr

    def recent(self):
        return json.loads(self.run_iptime("history", "--json")[0])

    def test_port_restore_only_touched_names_and_preview_changes_nothing(self):
        original = self.server.snapshot()["forwards"][0]
        self.run_iptime("port", "rm", original["name"], "--yes")
        entry, = self.recent()
        self.assertEqual(entry["captured"], ["ports"])
        path = self.home / "iptime-cli/history" / (entry["id"] + ".json")
        if os.name != "nt":  # POSIX mode bits mean nothing on Windows; the profile ACL protects it there.
            self.assertEqual(path.stat().st_mode & 0o077, 0)
        self.run_iptime("port", "add", "Unrelated", "--target", "192.0.2.2", "--ext", "30000", "--yes")
        state = self.server.snapshot()
        result, _ = self.run_iptime("undo", "--to", entry["id"], "--dry-run", "--json")
        self.assertEqual(json.loads(result)["would_send"][0]["body"]["method"], "portforward/add")
        self.assertEqual(self.server.state, state)
        self.assertEqual(len(self.recent()), 2)
        self.run_iptime("undo", "--to", entry["id"], "--yes")
        restored = next(x for x in self.server.state["forwards"] if x["name"] == original["name"])
        self.assertEqual({k: v for k, v in restored.items() if k != "priority"},
                         {k: v for k, v in original.items() if k != "priority"})
        self.assertIn("Unrelated", [x["name"] for x in self.server.state["forwards"]])
        self.run_iptime("undo", "--yes")  # Undoing an undo is itself reversible.
        self.assertNotIn(original["name"], [x["name"] for x in self.server.state["forwards"]])

    def test_dhcp_and_https_round_trips(self):
        reserved = self.server.snapshot()["reserved"]
        self.run_iptime("dhcp", "unreserve", reserved[0]["mac"], "--yes")
        self.run_iptime("undo", "--yes")
        self.assertEqual(self.server.state["reserved"], reserved)
        self.server.state["http"].update(remotehttps_flag=True, remotehttps_port=9443)
        http = self.server.snapshot()["http"]
        self.run_iptime("remote-admin", "off", "--yes")
        self.assertFalse(self.server.state["http"]["remotehttps_flag"])
        self.run_iptime("undo", "--yes")
        self.assertEqual(self.server.state["http"], http)

    def test_backup_and_restore_allow_only_supported_password_free_sections(self):
        before = self.server.snapshot()
        out, _ = self.run_iptime("backup", "--show-secrets")
        self.assertNotIn("example-wifi-key", out)
        backup = self.home / "backup.json"
        backup.write_text(out, encoding="utf-8")
        self.run_iptime("call", "upnp/config", "true", "--write", "--yes")
        self.assertTrue(self.server.state["upnp_enabled"])
        self.run_iptime("undo", "--yes")
        self.assertFalse(self.server.state["upnp_enabled"])
        self.run_iptime("port", "add", "New port", "--target", "192.0.2.2", "--ext", "5000", "--yes")
        result, _ = self.run_iptime("restore", str(backup), "--dry-run", "--json")
        preview = json.loads(result)
        self.assertIn("wifi", preview["not_restored"])
        self.assertEqual(preview["would_send"][0]["body"]["params"]["list"], ["New port"])
        self.assertNotEqual(self.server.state["forwards"], before["forwards"])
        self.run_iptime("restore", str(backup), "--yes")
        self.assertEqual(self.server.state["forwards"], before["forwards"])
        bad = json.loads(out)
        bad["mac"] = "AA:BB:CC:00:00:50"
        backup.write_text(json.dumps(bad), encoding="utf-8")
        _, stderr = self.run_iptime("restore", str(backup), "--yes", expected=1)
        self.assertIn("different router", stderr)

    def test_open_port_reserves_dynamic_client_and_undoes_both(self):
        argv = ("open-port", "Example service", "--device", "LAPTOP", "--port", "18080")
        before = self.server.snapshot()
        preview = json.loads(self.run_iptime(*argv, "--dry-run", "--json")[0])
        self.assertEqual([x["body"]["method"] for x in preview["would_send"]],
                         ["dhcpd/reservedaddr/add", "portforward/add"])
        self.assertEqual(preview["would_send"][0]["body"]["params"]["ip"], "192.168.0.20")
        self.assertEqual(self.server.state, before)
        self.assertEqual(self.recent(), [])
        self.run_iptime(*argv, expected=1)
        self.assertEqual(self.server.state, before)
        self.run_iptime(*argv, "--yes")
        self.assertEqual(self.server.state["reserved"][-1]["ip"], "192.168.0.20")
        self.assertEqual(self.server.state["forwards"][-1]["target"], "192.168.0.20")
        self.assertEqual(self.recent()[0]["captured"], ["ports", "dhcp"])
        self.run_iptime("undo", "--yes")
        self.assertEqual(self.server.state, before)

    def test_open_port_rejects_ambiguous_names_and_does_not_reserve_static_ip(self):
        state = self.server.state
        state["stations"][0]["info"]["name"] = "laptop"
        _, err = self.run_iptime("open-port", "Example", "--device", "laptop", "--port", "8080", "--yes", expected=1)
        self.assertIn("ambiguous", err)
        out, _ = self.run_iptime("open-port", "Example", "--device", "192.168.0.10", "--port", "8080", "--dry-run", "--json")
        self.assertEqual([x["body"]["method"] for x in json.loads(out)["would_send"]], ["portforward/add"])
        self.assertEqual(self.recent(), [])

    def test_wps_stop_is_not_undoable_and_wifi_enable_is(self):
        self.server.state["wps"][0].update(status="run", timeout=60)
        self.run_iptime("call", "wireless/wps/stop", "2g", "--write", "--yes")
        self.assertEqual(self.server.state["wps"][0]["status"], "stop")
        self.assertFalse(self.recent()[0]["undoable"])
        self.run_iptime("call", "wireless/bss/set", '{"bss":"2g.1","enable":false,"commit":true}', "--write", "--yes")
        self.server.state["wifi"][0]["ssid"] = "Changed independently"
        self.server.state["wifi"][1]["enable"] = False
        self.run_iptime("undo", "--yes")
        first, second = self.server.state["wifi"]
        self.assertEqual((first["enable"], first["ssid"], second["enable"]), (True, "Changed independently", False))

    def test_guest_wifi_checks_role_masks_passphrases_and_undoes_only_guest_flags(self):
        mesh = self.server.state["mesh"]
        _, stderr = self.run_iptime("guest-wifi", "on", "--dry-run", expected=1)
        self.assertIn("active EasyMesh controller", stderr)
        mesh["global"].update(enable=True, role="controller")
        mesh["wifi_band"][1]["separated"] = True
        before = self.server.snapshot()
        out, _ = self.run_iptime("guest-wifi", "on", "--dry-run", "--json", "--show-secrets")
        self.assertNotIn("example-guest-key", out)
        self.assertNotIn("example-mesh-key", out)
        self.assertEqual(len(json.loads(out)["would_send"]), 2)
        self.assertEqual(self.server.state, before)
        self.run_iptime("guest-wifi", "on", "--yes")
        self.assertTrue(mesh["wifi_all"][1]["enable"])
        self.assertTrue(mesh["wifi_band"][1]["bss"][1]["enable"])
        self.assertFalse(mesh["wifi_band"][0]["bss"][1]["enable"])
        entry = self.recent()[0]
        doc = json.loads((self.home / "iptime-cli/history" / (entry["id"] + ".json")).read_text())
        self.assertEqual(doc["settings"], {"guest-wifi": {"all": False, "5g": False}})
        mesh["wifi_all"][0]["password"] = "changed-outside-iptime"
        out, _ = self.run_iptime("undo", "--dry-run", "--json")
        self.assertNotIn("changed-outside-iptime", out)
        self.run_iptime("undo", "--yes")
        self.assertFalse(mesh["wifi_all"][1]["enable"])
        self.assertFalse(mesh["wifi_band"][1]["bss"][1]["enable"])
        self.assertEqual(mesh["wifi_all"][0]["password"], "changed-outside-iptime")

    def test_write_requires_saved_snapshot(self):
        with mock.patch("iptime_cli.history.write_json", side_effect=OSError("disk full")):
            _, stderr = self.run_iptime("remote-admin", "on", "--yes", expected=1)
        self.assertIn("error: disk full", stderr)
        self.assertFalse(self.server.state["http"]["remotehttp_flag"])
        self.assertFalse(any(classify(x["method"], x.get("params")) == "write" for x in self.server.calls))
        self.run_iptime("port", "rm", "Web server", "--dry-run")
        self.assertEqual(self.recent(), [])

    def test_checkup_is_read_only_and_speaks_korean(self):
        state = self.server.state
        state["admin_changed"] = False
        state["http"]["remotehttps_flag"] = True
        state["upnp_enabled"] = True
        state["wifi"][0]["authenc"] = "open"
        state["wps"][0]["status"] = "run"
        state["forwards"][0].update(name="Name 'quoted'; safe", dst={"start": 445})
        before = self.server.snapshot()
        out, _ = self.run_iptime("checkup", "--json", "--show-secrets")
        self.assertNotIn("example-wifi-key", out)
        report = json.loads(out)
        self.assertEqual({x["check"] for x in report["findings"]},
                         {"admin-password", "remote-admin", "firmware", "port-forward", "wps", "wifi-encryption", "upnp"})
        self.assertEqual(report["unavailable"], [])
        self.assertTrue(all(classify(x["method"], x.get("params")) == "read" for x in self.server.calls))
        for x in report["findings"]:
            if x["fix_command"]:
                self.run_iptime(*shlex.split(x["fix_command"])[1:])
        self.assertEqual(self.server.state, before)
        with mock.patch.dict(os.environ, {"LANG": "ko_KR.UTF-8"}):
            self.assertIn("관리자 계정", self.run_iptime("checkup")[0])

    def test_unknown_check_is_not_reported_safe_or_risky(self):
        original = Handler.dispatch
        with mock.patch.object(Handler, "dispatch", staticmethod(
                lambda st, method, params: err(-32601, "Method not found") if method == "upnp/config"
                else original(st, method, params))):
            data = json.loads(self.run_iptime("checkup", "--json")[0])
            self.assertIn("upnp", data["unavailable"])
            self.assertNotIn("upnp", {x["check"] for x in data["findings"]})
            backup = json.loads(self.run_iptime("backup")[0])
            self.assertIn("upnp", backup["unavailable"])
            self.assertNotIn("upnp", backup["settings"])
