"""Opt-in, one dedicated local llama-server smoke. No production gate or
distributed execution. Only pre-authorized immutable GGUF + installed binary.
No pulls, network listener, tools, historical storage writes or secret logs."""
import hashlib
import http.client
import json
import os
import pathlib
import secrets
import signal
import socket
import stat
import subprocess
import tempfile
import time

ROOT = pathlib.Path(__file__).resolve().parent.parent
MODEL = ROOT.parent.parent / "llama-exact" / "model.gguf"
ARTIFACT = "74a4da8c9fdbcd15bd1f6d01d621410d31c6fc00986f5eb687824e7b93d7a9db"
RUNTIME = "9be695fe81e195f35e9d1397d5c4a9946b710b83015ec0dd24ce35eee163a8d1"
VERSION = "0.9.0 (build 12110, commit cd959bae9)"
BINARY = pathlib.Path("/opt/homebrew/bin/llama-server").resolve()
SELECTOR = "qwen2.5-0.5b-instruct-q4_k_m"
CODEC = ROOT / "target/debug/examples/llama_standalone"
MAX = 1024 * 1024

def fingerprint(p):
    st = p.lstat()
    assert stat.S_ISREG(st.st_mode) and not p.is_symlink()
    return (st.st_dev, st.st_ino, st.st_size, st.st_mtime_ns, st.st_ctime_ns, st.st_mode, st.st_uid, st.st_nlink)

def hash_file(p):
    before = fingerprint(p)
    with p.open("rb") as f:
        digest = hashlib.file_digest(f, "sha256").hexdigest()
    assert fingerprint(p) == before
    return digest, before

def runtime_files():
    assert str(BINARY).startswith("/opt/homebrew/Cellar/llama.cpp/") and BINARY.name == "llama-server"
    files = [("server", BINARY)]
    roots = [("llama", BINARY.parent.parent / "lib"),
             ("ggml", pathlib.Path("/opt/homebrew/opt/ggml/lib")),
             ("openssl", pathlib.Path("/opt/homebrew/opt/openssl@4/lib"))]
    for prefix, root in roots:
        root = root.resolve()
        assert str(root).startswith("/opt/homebrew/Cellar/")
        for item in sorted(root.iterdir()):
            if item.name.endswith(".dylib"):
                resolved = item.resolve()
                assert resolved.is_relative_to(root)
                files.append((prefix + "/" + item.name, resolved))
    return files

class UnixHttp(http.client.HTTPConnection):
    def __init__(self, path, timeout):
        super().__init__("localhost", timeout=timeout)
        self.path = path
    def connect(self):
        self.sock = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
        self.sock.settimeout(self.timeout)
        self.sock.connect(self.path)

def request(path, key, endpoint, body=None, timeout=3):
    conn = UnixHttp(path, timeout)
    try:
        headers = {"Authorization": "Bearer " + key}
        if body is not None:
            headers["Content-Type"] = "application/json"
        conn.request("POST" if body is not None else "GET", endpoint, body=body, headers=headers)
        response = conn.getresponse()
        raw = response.read(MAX + 1)
        assert len(raw) <= MAX
        return response.status, raw
    finally:
        conn.close()

def main():
    # Do not compete with an already running llama-server.
    existing = subprocess.run(["/usr/bin/pgrep", "-x", "llama-server"], capture_output=True, timeout=2)
    if existing.returncode != 1:
        raise RuntimeError("local runtime already present or process probe failed")
    st = MODEL.lstat()
    assert st.st_uid == os.getuid() and st.st_nlink == 1 and not st.st_mode & 0o222
    artifact, model_stat = hash_file(MODEL)
    assert artifact == ARTIFACT
    sha = hashlib.sha256()
    verified = []
    for name, path in runtime_files():
        digest, info = hash_file(path)
        sha.update((name + "\0" + digest + "\0").encode())
        verified.append((path, info))
    assert sha.hexdigest() == RUNTIME
    print("Authorized artifact and pinned runtime composite digest verified", flush=True)
    with tempfile.TemporaryDirectory(prefix="loxi35-", dir="/private/tmp") as tmp:
        env = {"PATH": "/usr/bin:/bin", "HOME": tmp, "TMPDIR": tmp, "LC_ALL": "C"}
        version = subprocess.run([str(BINARY), "--version"], env=env, capture_output=True, timeout=5, check=True)
        assert ("version: " + VERSION).encode() in version.stdout + version.stderr
        sock = tmp + "/s.sock"
        key = secrets.token_hex(32)
        key_path = pathlib.Path(tmp) / "key"
        with os.fdopen(os.open(key_path, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600), "w") as f:
            f.write(key + "\n")
        assert fingerprint(MODEL) == model_stat
        assert all(fingerprint(p) == info for p, info in verified)
        assert pathlib.Path("/opt/homebrew/bin/llama-server").resolve() == BINARY
        body = subprocess.run([str(CODEC), "request"], capture_output=True, timeout=3, check=True).stdout
        # Fixed local process, no task-selected executable, path, runtime args or URL.
        args = [str(BINARY), "--model", str(MODEL), "--alias", SELECTOR, "--host", sock,
                "--api-key-file", str(key_path), "--offline", "--no-agent", "--no-webui",
                "--no-ui-mcp-proxy", "--no-slots", "--no-context-shift", "--no-cache-prompt",
                "--parallel", "1", "--ctx-size", "2048", "--threads", "2", "--threads-batch", "2",
                "--n-gpu-layers", "0", "--predict", "16", "--no-warmup", "--load-mode", "none",
                "--log-disable", "--jinja"]
        child = subprocess.Popen(args, cwd=tmp, env=env, stdin=subprocess.DEVNULL,
                                 stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
                                 start_new_session=True)
        try:
            deadline = time.monotonic() + 35
            while time.monotonic() < deadline:
                if child.poll() is not None:
                    raise RuntimeError("local runtime exited before ready")
                try:
                    status, raw = request(sock, key, "/health", timeout=1)
                    if status == 200 and json.loads(raw).get("status") == "ok":
                        break
                except (OSError, http.client.HTTPException):
                    pass
                time.sleep(0.1)
            else:
                raise RuntimeError("startup deadline")
            # ONE actual inference POST. No retry, no fallback.
            start = time.monotonic()
            status, raw = request(sock, key, "/v1/chat/completions", body, timeout=25)
            elapsed = int((time.monotonic() - start) * 1000)
            assert status == 200 and fingerprint(MODEL) == model_stat
            assert all(fingerprint(p) == info for p, info in verified)
            subprocess.run([str(CODEC), "response"], input=raw, timeout=3, check=True)
            print("local response fully drained; observed request_ms=" + str(elapsed), flush=True)
        finally:
            # Only this original process group, while its leader is known
            # live. A waited child is not proof of all hardware cessation.
            if child.poll() is None:
                os.killpg(child.pid, signal.SIGTERM)
                try:
                    child.wait(timeout=4)
                except subprocess.TimeoutExpired:
                    if child.poll() is None:
                        os.killpg(child.pid, signal.SIGKILL)
                    child.wait(timeout=4)
            else:
                child.wait()
            print("original local child waited; no distributed ACK or receipt", flush=True)

if __name__ == "__main__":
    main()
