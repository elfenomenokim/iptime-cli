"""MCP over a real stdio subprocess, connected only to the loopback fake router."""
from __future__ import annotations

import json
import os
import subprocess
import sys
import tempfile
import unittest

from iptime_cli.catalog import classify
from test_regressions import serve


class TestMcp(unittest.TestCase):
    def setUp(self):
        state = tempfile.TemporaryDirectory()
        self.addCleanup(state.cleanup)
        self.env = {**os.environ, "IPTIME_PASSWORD": "secret", "XDG_STATE_HOME": state.name,
                    "IPTIME_CONFIG": os.path.join(state.name, "no-config")}
        self.server, self.host = serve()
        self.addCleanup(self.server.server_close)
        self.addCleanup(self.server.shutdown)

    def requests(self, *messages):
        lines = [json.dumps({"jsonrpc": "2.0", **msg}) for msg in messages]
        run = subprocess.run([sys.executable, "-m", "iptime_cli", "mcp", "--host", self.host, "--user", "admin"],
                             input="\n".join(lines) + "\n", text=True, capture_output=True, env=self.env, timeout=10)
        self.assertEqual(run.returncode, 0, run.stderr)
        self.assertEqual(run.stderr, "")
        return {msg["id"]: msg["result"] for msg in map(json.loads, run.stdout.splitlines())}

    @staticmethod
    def call(i, name, /, **kwargs):
        return {"id": i, "method": "tools/call", "params": {"name": name, "arguments": kwargs}}

    @staticmethod
    def content(reply):
        return json.loads(reply["content"][0]["text"])

    def test_initialize_list_and_read_tools(self):
        replies = self.requests({"id": 1, "method": "initialize", "params": {"protocolVersion": "2024-11-05"}},
                                {"method": "notifications/initialized"}, {"id": 2, "method": "tools/list"},
                                *(self.call(i, name) for i, name in enumerate(
                                    ("info", "clients", "checkup", "port_list", "history"), 3)))
        self.assertEqual(set(replies), set(range(1, 8)))
        self.assertEqual(replies[1]["protocolVersion"], "2024-11-05")
        self.assertIn("tools", replies[1]["capabilities"])
        self.assertTrue({"info", "clients", "checkup", "port_list", "history", "undo"} <=
                        {tool["name"] for tool in replies[2]["tools"]})
        self.assertEqual(self.content(replies[3])["product"]["name"], "ipTIME FAKE-1000")
        self.assertTrue(self.content(replies[4]))
        self.assertEqual(self.content(replies[5])["unavailable"], [])
        self.assertTrue(self.content(replies[6]))
        self.assertEqual(self.content(replies[7]), [])
        self.assertTrue(all(classify(x["method"], x.get("params")) == "read" for x in self.server.calls))

    def test_only_matching_preview_and_boolean_confirm_write_then_undo(self):
        p = {"name": "--yes", "target": "192.0.2.2", "port": 8085}
        replies = self.requests(self.call(1, "port_add", **p, confirm=True),
                                self.call(2, "port_add", **p, confirm="true"),
                                self.call(3, "port_add", **p),
                                self.call(4, "port_add", **{**p, "port": 8086}, confirm=True),
                                self.call(5, "port_add", **p),
                                self.call(6, "port_add", **p, confirm=True),
                                self.call(7, "history"),
                                self.call(8, "undo"), self.call(9, "undo", confirm=True))
        for i in (1, 2, 4):
            self.assertTrue(replies[i]["isError"], replies[i])
        preview = self.content(replies[3])
        self.assertTrue(preview["dry_run"])
        self.assertEqual(preview["would_send"]["body"]["params"]["name"], "--yes")
        self.assertTrue(self.content(replies[6])["ok"])
        self.assertTrue(self.content(replies[7])[0]["undoable"])
        self.assertTrue(self.content(replies[8])["dry_run"])
        self.assertTrue(self.content(replies[9])["ok"])
        self.assertEqual([x["method"] for x in self.server.calls if classify(x["method"], x.get("params")) == "write"],
                         ["portforward/add", "portforward/del"])
        self.assertNotIn("--yes", [x["name"] for x in self.server.state["forwards"]])
