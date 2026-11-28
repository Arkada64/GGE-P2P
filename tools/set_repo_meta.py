"""Set the repo description/topics via the GitHub API.

Uses whatever credential git already stores for github.com, and never prints it.
If no credential is available it prints what to paste into the repo settings
instead, rather than failing silently.
"""
import base64
import json
import os
import subprocess
import sys
import urllib.error
import urllib.request

REPO = "Arkada64/GGXNET"
DESCRIPTION = (
    "Experimental GasGuzzlers Extreme multiplayer: stock dedicated server, Steam P2P "
    "transport, one-click joins, and an optional XInput shim for modern controllers."
)
TOPICS = [
    "gasguzzlers-extreme",
    "steam-p2p",
    "steamworks",
    "dedicated-server",
    "multiplayer",
    "reverse-engineering",
    "xinput",
    "controller-support",
    "experimental",
    "rust",
    "windows",
]


def stored_credential():
    env = dict(os.environ, GIT_TERMINAL_PROMPT="0")
    try:
        p = subprocess.run(
            ["git", "credential", "fill"],
            input=b"protocol=https\nhost=github.com\n\n",
            capture_output=True,
            env=env,
            timeout=20,
        )
    except Exception as e:  # noqa: BLE001
        return None, str(e)
    if p.returncode != 0:
        return None, "git had no stored credential"
    fields = {}
    for line in p.stdout.decode(errors="replace").splitlines():
        if "=" in line:
            k, v = line.split("=", 1)
            fields[k.strip()] = v.strip()
    if not fields.get("password"):
        return None, "credential had no password/token"
    return (fields.get("username", "x-access-token"), fields["password"]), None


def call(method, url, token, payload):
    req = urllib.request.Request(
        url,
        method=method,
        data=json.dumps(payload).encode() if payload is not None else None,
        headers={
            "Authorization": "Basic "
            + base64.b64encode(f"{token[0]}:{token[1]}".encode()).decode(),
            "Accept": "application/vnd.github+json",
            "Content-Type": "application/json",
            "User-Agent": "gge-p2p-meta",
        },
    )
    try:
        with urllib.request.urlopen(req, timeout=25) as r:
            return r.status, r.read().decode(errors="replace")
    except urllib.error.HTTPError as e:
        return e.code, e.read().decode(errors="replace")


def main():
    token, why = stored_credential()
    if token is None:
        print(f"no usable credential: {why}")
        print("\nSet it manually instead (repo -> gear icon next to About):")
        print(f"  description: {DESCRIPTION}")
        print(f"  topics: {', '.join(TOPICS)}")
        return 1

    status, body = call(
        "PATCH", f"https://api.github.com/repos/{REPO}", token, {"description": DESCRIPTION}
    )
    print("description:", status)
    if status >= 300:
        print(body[:300])
        return 1
    try:
        print("  now:", repr(json.loads(body).get("description")))
    except Exception:  # noqa: BLE001
        pass

    status, body = call(
        "PUT", f"https://api.github.com/repos/{REPO}/topics", token, {"names": TOPICS}
    )
    print("topics:", status)
    if status >= 300:
        print(body[:300])
        return 1
    try:
        print("  now:", json.loads(body).get("names"))
    except Exception:  # noqa: BLE001
        pass
    return 0


if __name__ == "__main__":
    sys.exit(main())
