import fcntl
import os
import pty
import re
import select
import shlex
import shutil
import signal
import struct
import subprocess
import tempfile
import termios
import time
import unittest
from pathlib import Path


ROOT = Path(__file__).resolve().parents[3]
ZSH_FILES = sorted((ROOT / "shell" / "zsh").rglob("*.zsh")) + [
    ROOT / "scripts" / "zsh" / "smart-terminal.zsh"
]


class InteractiveZsh:
    def __init__(self, directory, fetch_delay="", auto_suggest=True):
        self.directory = Path(directory)
        self.output = bytearray()
        self.query_log = self.directory / "queries.log"
        binary_dir = self.directory / "bin"
        binary_dir.mkdir()
        stub = binary_dir / "smart-terminal"
        stub.write_text(
            "#!/bin/sh\n"
            "printf 'query=%s\\n' \"$2\" >> \"$QUERY_LOG\"\n"
            "if [ -n \"${FETCH_DELAY:-}\" ]; then sleep \"$FETCH_DELAY\"; fi\n"
            "printf '%s\\n' 'SMART_TERMINAL_NEXT_CMD_V1' 'test suggestion' "
            "'Full' 'printf \"$ACCEPTED_TEXT\"'\n",
            encoding="utf-8",
        )
        stub.chmod(0o755)
        self.environment = os.environ.copy()
        self.environment.update(
            {
                "ZDOTDIR": str(self.directory),
                "TMPDIR": str(self.directory),
                "PATH": f"{binary_dir}:{self.environment.get('PATH', '')}",
                "QUERY_LOG": str(self.query_log),
                "ACCEPTED_TEXT": "ZSH_TEST_COMMAND_RAN",
                "SMART_TERMINAL_AUTO": "1" if auto_suggest else "0",
                "TERM": "xterm-256color",
                "HISTFILE": "/dev/null",
            }
        )
        self.environment.pop("AI_HANDOFF_DIR", None)
        self.environment.pop("SMART_TERMINAL_SUGGESTION_DIR", None)
        if fetch_delay:
            self.environment["FETCH_DELAY"] = fetch_delay

        self.pid, self.fd = pty.fork()
        if self.pid == 0:
            os.environ.update(self.environment)
            os.execv(shutil.which("zsh"), ["zsh", "-f", "-i"])
        fcntl.ioctl(self.fd, termios.TIOCSWINSZ, struct.pack("HHHH", 24, 100, 0, 0))

    def send(self, data):
        if isinstance(data, str):
            data = data.encode()
        os.write(self.fd, data)

    def drain(self, duration=0.05):
        deadline = time.monotonic() + duration
        while time.monotonic() < deadline:
            ready, _, _ = select.select([self.fd], [], [], min(0.05, deadline - time.monotonic()))
            if not ready:
                continue
            try:
                chunk = os.read(self.fd, 8192)
            except OSError:
                return
            if not chunk:
                return
            self.output.extend(chunk)

    def plain_output(self):
        return re.sub(rb"\x1b\[[0-?]*[ -/]*[@-~]", b"", self.output)

    def wait_for(self, predicate, timeout=5):
        deadline = time.monotonic() + timeout
        while time.monotonic() < deadline:
            self.drain()
            if predicate():
                return True
        return predicate()

    def close(self):
        if self.fd is None:
            return
        try:
            os.write(self.fd, b"\x03")
            self.drain(0.05)
            os.write(self.fd, b"\x04")
        except OSError:
            pass
        deadline = time.monotonic() + 3
        exited = False
        while time.monotonic() < deadline:
            self.drain(0.05)
            try:
                waited, _ = os.waitpid(self.pid, os.WNOHANG)
            except ChildProcessError:
                exited = True
                break
            if waited:
                exited = True
                break
        if not exited:
            try:
                os.kill(self.pid, signal.SIGTERM)
                os.waitpid(self.pid, 0)
            except (ChildProcessError, ProcessLookupError):
                pass
        os.close(self.fd)
        self.fd = None


@unittest.skipUnless(shutil.which("zsh") and hasattr(os, "fork"), "requires Zsh and a POSIX PTY")
class ZshIntegrationTests(unittest.TestCase):
    def start_shell(self, fetch_delay="", auto_suggest=True):
        temporary = tempfile.TemporaryDirectory(prefix="smart-terminal-zsh-test-")
        self.addCleanup(temporary.cleanup)
        shell = InteractiveZsh(temporary.name, fetch_delay, auto_suggest)
        self.addCleanup(shell.close)
        plugin = shlex.quote(str(ROOT / "shell/zsh/smart-terminal.plugin.zsh"))
        shell.send(f"source {plugin}; PROMPT='TEST> '; RPROMPT=''\r")
        self.assertTrue(
            shell.wait_for(lambda: b"TEST> " in shell.output),
            f"Zsh prompt did not start; output={shell.plain_output()[-2000:]!r}",
        )
        return shell, Path(temporary.name)

    def test_all_zsh_entrypoints_and_modules_parse(self):
        for path in ZSH_FILES:
            with self.subTest(path=path.relative_to(ROOT)):
                result = subprocess.run(
                    [shutil.which("zsh"), "-n", str(path)],
                    capture_output=True,
                    text=True,
                )
                self.assertEqual(result.returncode, 0, result.stderr)

    def test_question_trigger_guards(self):
        state = ROOT / "shell/zsh/lib/00-state.zsh"
        trigger = ROOT / "shell/zsh/lib/40-autosuggest.zsh"
        script = f"""
source {shlex.quote(str(state))}
source {shlex.quote(str(trigger))}
AI_AUTO_SUGGEST=1
_ai_should_autotrigger 'kill process on port 3000?' || exit 1
if _ai_should_autotrigger 'ls file?'; then exit 2; fi
if _ai_should_autotrigger '# comment?'; then exit 3; fi
if _ai_should_autotrigger 'open https://example.com?'; then exit 4; fi
AI_AUTO_SUGGEST=0
if _ai_should_autotrigger 'kill process on port 3000?'; then exit 5; fi
rmdir "$AI_HANDOFF_DIR"
"""
        result = subprocess.run(
            [shutil.which("zsh"), "-fc", script],
            capture_output=True,
            text=True,
            env={
                key: value
                for key, value in os.environ.items()
                if key not in {"AI_HANDOFF_DIR", "SMART_TERMINAL_SUGGESTION_DIR"}
            },
        )
        self.assertEqual(result.returncode, 0, result.stderr)

    def test_auto_question_is_normalized_and_right_arrow_accepts(self):
        shell, _ = self.start_shell(fetch_delay="2")
        shell.send("show me branches?")

        query_seen = lambda: shell.query_log.exists() and "query=show me branches\n" in shell.query_log.read_text()
        self.assertTrue(shell.wait_for(query_seen), "automatic request did not strip the trailing '?'")

        pulse_seen = lambda: {b"38;5;240m", b"38;5;241m", b"38;5;242m"}.issubset(
            {match.group(0) for match in re.finditer(rb"38;5;24[0-2]m", shell.output)}
        )
        self.assertTrue(shell.wait_for(pulse_seen, timeout=4), "automatic loading pulse did not redraw")
        self.assertTrue(
            shell.wait_for(lambda: b'printf "$ACCEPTED_TEXT"' in shell.plain_output()),
            "suggestion was not rendered",
        )

        shell.send(b"\x1b[C\r")
        self.assertTrue(
            shell.wait_for(lambda: b"ZSH_TEST_COMMAND_RAN" in shell.output),
            "Right Arrow did not accept and run the suggestion",
        )

    def test_ctrl_g_fetches_from_empty_prompt(self):
        shell, _ = self.start_shell(auto_suggest=False)
        shell.send(b"\x07")

        query_seen = lambda: shell.query_log.exists() and "query=\n" in shell.query_log.read_text()
        self.assertTrue(shell.wait_for(query_seen), "Ctrl+G did not request a suggestion for an empty buffer")
        self.assertTrue(
            shell.wait_for(lambda: b'printf "$ACCEPTED_TEXT"' in shell.plain_output()),
            "manual suggestion was not rendered",
        )

        shell.send(b"\x1b[C\r")
        self.assertTrue(
            shell.wait_for(lambda: b"ZSH_TEST_COMMAND_RAN" in shell.output),
            "Right Arrow did not accept and run the manual suggestion",
        )

    def test_session_preferences_file_is_not_consumed_as_a_suggestion(self):
        shell, directory = self.start_shell(auto_suggest=False)
        result = directory / "preferences-check"
        shell.send(
            'print -r -- "session preferences" > "$SMART_TERMINAL_SUGGESTION_DIR/next_cmd_preferences.md"; '
            f'_ai_receive_investigator_suggestion; print -r -- "$AI_LAST_SUGGESTION" > {shlex.quote(str(result))}\r'
        )
        self.assertTrue(
            shell.wait_for(result.exists),
            "session preferences check did not run",
        )
        self.assertEqual(result.read_text(), "\n")

    def test_right_arrow_moves_cursor_without_suggestion(self):
        shell, _ = self.start_shell()
        shell.send(b"echo ab\x01" + b"\x1b[C" * 5 + b"X\r")
        self.assertTrue(shell.wait_for(lambda: b"Xab" in shell.output), "Right Arrow stopped moving the cursor")

    def test_stderr_is_forwarded_and_snapshotted(self):
        shell, directory = self.start_shell()
        paths_file = directory / "error-paths"
        shell.send(f'printf "%s|%s\\n" "$ERR_STREAM" "$ERR_LAST" > {shlex.quote(str(paths_file))}\r')
        self.assertTrue(shell.wait_for(paths_file.exists), "could not read stderr capture paths")
        stream_path, last_path = paths_file.read_text().strip().split("|", 1)

        shell.send("print -r -- ZSH_INTEGRATION_STDERR >&2\r")
        self.assertTrue(
            shell.wait_for(lambda: b"ZSH_INTEGRATION_STDERR" in shell.output),
            "stderr was not preserved on the terminal",
        )
        last_error = Path(last_path)
        self.assertTrue(
            shell.wait_for(
                lambda: last_error.exists() and "ZSH_INTEGRATION_STDERR" in last_error.read_text(),
                timeout=5,
            ),
            f"stderr was not copied into {last_path} (stream: {stream_path})",
        )


if __name__ == "__main__":
    unittest.main()
