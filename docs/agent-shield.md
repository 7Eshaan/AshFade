# Agent Shield on macOS

Agent Shield supplies screenshots to computer-use clients that let you replace their screenshot callback. The CLI has no listener, clipboard output, recording, image files or input control.

## Set up the source

1. Open **Live Shield** in Kakusu. Select a display and preferably a single application. Check blocked applications and add pins. If the source changed, use **Check locally** and then **Share source** to confirm it. Stop the desktop preview when done. Verify the preferences saved successfully.
2. Grant macOS Screen Recording permission to the trusted process launching Kakusu. The CLI checks permission without prompting. Your terminal or launcher may have different permissions from the app.
3. Use a trusted launcher with a fixed executable and environment. Prevent the agent from changing the executable, policy, `HOME` or `XDG_CONFIG_HOME`. Disable raw screenshot fallbacks. Restrict independent capture, accessibility, clipboard and file access wherever possible.
4. Test with synthetic content. Excluded windows can reveal windows behind them. Check the actual image received by your client.

The CLI reads saved desktop preferences at `$XDG_CONFIG_HOME/kakusu/config.toml` or `~/.config/kakusu/config.toml`. It ignores project-local rules and screenshot exceptions. It uses the saved source, exclusions, global and display pins, notification protection, Paranoid detection, QR scanning, at least eight pixels of padding, and the regional, barcode and custom rule settings. Auto and Apple Vision use Vision here. The ocrs preference uses the embedded engine.

## One observation

```sh
kakusu capture --shield --stdout
```

On success stdout contains exactly one metadata-free RGB PNG on a 1920 × 1080 canvas. Diagnostics go to stderr. Discard partial output on any failure. Each invocation starts a new source snapshot. With **All allowed apps**, newly launched apps can appear on the next request.

A Python callback can return PNG bytes directly.

```python
import subprocess

def observe(kakusu):
    return subprocess.run(
        [kakusu, "capture", "--shield", "--stdout"],
        check=True, stdout=subprocess.PIPE, timeout=20,
    ).stdout
```

## Persistent standard I/O

```sh
kakusu capture --shield --stdio
```

Write the ASCII line `capture\n` and flush. Read one newline-terminated JSON header followed immediately by exactly `bytes` binary PNG bytes. There is no newline after the PNG. Repeat sequentially. Close stdin to end the session.

Native capture starts on the first request and remains active between requests, with one latest-frame slot. The source snapshot stays fixed. OCR and PNG encoding run on demand. An idle desktop can return the same image.

| Header field | Meaning |
|---|---|
| `version` | Integer 1 |
| `bytes` | Exact PNG byte count |
| `content` | Active display rectangle in PNG pixels with integer `x`, `y`, `width` and `height` |
| `display_points` | Core Graphics display bounds in points, ordered x, y, width, height. Origins can be negative. |

Use a child process opened with buffered binary stdin and stdout pipes. Keep stderr separate. Enforce a timeout in the supervisor and terminate the child on any protocol error.

```python
import json

def request(child):
    child.stdin.write(b"capture\n")
    child.stdin.flush()
    line = child.stdout.readline(4096)
    if not line.endswith(b"\n"):
        raise RuntimeError("Missing Agent Shield response")
    header = json.loads(line)
    n = header["bytes"]
    if header["version"] != 1 or not 0 < n <= 16 * 1024 * 1024:
        raise ValueError("Invalid header")
    png = child.stdout.read(n)
    if len(png) != n or not png.startswith(b"\x89PNG\r\n\x1a\n"):
        raise ValueError("Incomplete observation")
    return png, header

def screen_point(header, x, y):
    r = header["content"]
    dx, dy, w, h = header["display_points"]
    u = (x - r["x"]) / r["width"]
    v = (y - r["y"]) / r["height"]
    if not (0 <= u < 1 and 0 <= v < 1):
        raise ValueError("Point outside the captured display")
    return dx + u * w, dy + v * h
```

Recheck the scene before acting on coordinates. A malformed request, invalid or changed preferences, unavailable source, revoked permission or failed analysis ends the session. Confirm policy changes before relaunching.

**Desktop blackout stops the desktop preview only.** Close stdin or terminate the trusted CLI child when finished. Only returned images are protected. OCR can miss secrets. An agent with independent access can bypass Kakusu, and a client can store or transmit the images it receives.
