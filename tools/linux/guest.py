#!/usr/bin/env python3
# Uses an installed Kryv from the start to the end, in a Linux that can be thrown away:
#   guest.py FOLDER [PROGRAM]
# It leaves the results and the pictures in FOLDER. PROGRAM is the application, by default `kryv-app`; give it an AppImage to
# try that one. It needs python3, git, xvfb, openbox, xdotool, xclip and imagemagick. All the data is invented, and it refuses
# to start if the user has a vault.
import os, pty, re, secrets, select, shutil, stat, subprocess, sys, time
from pathlib import Path

OUT = Path(sys.argv[1]).resolve()
APP = sys.argv[2] if len(sys.argv) > 2 else "kryv-app"
HOME = Path.home()
DATA = Path(os.environ.get("XDG_DATA_HOME") or HOME / ".local/share") / "kryv"
SHOP = HOME / "kryv guest/my shop"
PASSWORD = secrets.token_hex(12)
VALUE = "works-" + secrets.token_hex(8)
failed = 0
lines = []


def say(text):
    print(text, flush=True)
    lines.append(text)


def step(name):
    def run(action):
        global failed
        start = time.time()
        try:
            note = action()
            say(f"PASS {name}{f': {note}' if note else ''} ({time.time() - start:.1f} s)")
        except Exception as error:
            failed += 1
            say(f"FAIL {name}: {type(error).__name__}: {error}")
        return action
    return run


def check(condition, text):
    if not condition:
        raise AssertionError(text)


def kryv(*args, answers=(), code=0, cwd=SHOP, env=None):
    """Runs the command in a terminal of its own, and answers each prompt."""
    child, terminal = pty.fork()
    if child == 0:
        os.chdir(cwd)
        os.execvpe("kryv", ["kryv", *args], {**os.environ, **(env or {})})
    text, answers, end = "", list(answers), time.time() + 60
    seen = 0
    while True:
        if time.time() > end:
            os.kill(child, 9)
            raise TimeoutError(f"kryv {args[0]} did not end: {text[-300:]}")
        if select.select([terminal], [], [], 0.2)[0]:
            try:
                data = os.read(terminal, 65536)
            except OSError:
                break
            if not data:
                break
            text += data.decode(errors="replace")
        elif answers and len(text) > seen and re.search(r"(: |\[y/N\] )$", text):
            seen = len(text)
            os.write(terminal, answers.pop(0).encode() + b"\n")
    got = os.waitstatus_to_exitcode(os.waitpid(child, 0)[1])
    check(got == code, f"kryv {' '.join(args)} returned {got}, not {code}: {text[-400:]}")
    check(PASSWORD not in text, "the terminal shows the password")
    return text


def mode(path):
    return stat.S_IMODE(os.stat(path).st_mode)


def shot(name):
    subprocess.run(["import", "-window", "root", str(OUT / f"{name}.png")], check=True)


def windows():
    found = subprocess.run(["xdotool", "search", "--onlyvisible", "--name", "^Kryv$"], capture_output=True, text=True)
    return found.stdout.split()


def wait(condition, text, seconds=20):
    end = time.time() + seconds
    while time.time() < end:
        got = condition()
        if got:
            return got
        time.sleep(0.1)
    raise TimeoutError(text)


def type_in(text):
    subprocess.run(["xdotool", "type", "--delay", "15", text], check=True)


def key(name):
    subprocess.run(["xdotool", "key", name], check=True)


check(not DATA.exists() and "KRYV_HOME" not in os.environ, "this user already has a vault")
OUT.mkdir(parents=True, exist_ok=True)
SHOP.mkdir(parents=True)
system = re.search(r'PRETTY_NAME="(.*)"', Path("/etc/os-release").read_text())[1]
say(f"{system}, kernel {os.uname().release}, {kryv('--version').strip()}, {APP}")
recovery = ""


@step("create a vault, in a folder that only the user can open")
def _():
    global recovery
    text = kryv("init", answers=[PASSWORD, PASSWORD])
    recovery = re.search(r"(?:[A-Z0-9]{4,}-){4,}[A-Z0-9]+", text)[0]
    check(mode(DATA) == 0o700, f"the folder is {mode(DATA):o}")
    check(mode(DATA / "vault.db") == 0o600, f"the vault is {mode(DATA / 'vault.db'):o}")


@step("unlock, push, delete the file and pull it again")
def _():
    kryv("unlock", answers=["not the password"], code=3)
    kryv("unlock", answers=[PASSWORD])
    subprocess.run(["git", "init", "-q", str(SHOP)], check=True)
    (SHOP / ".gitignore").write_text(".env\n")
    (SHOP / ".env").write_text(f"KRYV_GUEST={VALUE}\nEMPTY=\n")
    for command in (["project", "add"], ["push"], ["status"]):
        check(VALUE not in kryv(*command), f"{command[0]} shows a value")
    (SHOP / ".env").unlink()
    kryv("pull")
    check((SHOP / ".env").read_text() == f"KRYV_GUEST={VALUE}\nEMPTY=\n", "the file came back different")
    check(mode(SHOP / ".env") == 0o600, f"the file is {mode(SHOP / '.env'):o}")


@step("run a program with the variables, and get its exit code")
def _():
    (SHOP / ".env").unlink()
    kryv("run", "--", "sh", "-c", f'test "$KRYV_GUEST" = {VALUE} && exit 42', code=42)
    (SHOP / "script.sh").write_text('#!/bin/sh\necho "got $KRYV_GUEST"\n')
    (SHOP / "script.sh").chmod(0o755)
    check(f"got {VALUE}" in kryv("run", "--", "./script.sh"), "the script did not get the value")
    kryv("run", "--", "no-such-program", code=125)


@step("the vault and the other files do not have the value")
def _():
    for path in DATA.iterdir():
        check(VALUE.encode() not in path.read_bytes(), f"{path.name} has it")


@step("doctor and leaks find nothing wrong")
def _():
    kryv("doctor")
    kryv("leaks")


@step("lock, and nothing opens without the password")
def _():
    kryv("lock")
    kryv("run", "--", "true", code=125)
    kryv("push", code=3)


@step("export, and restore the backup with each secret")
def _():
    backup = SHOP.parent / "backup.kryv"
    kryv("unlock", answers=[PASSWORD])
    kryv("export", str(backup))
    check(mode(backup) == 0o600, f"the backup is {mode(backup):o}")
    for name, option, secret in (("one", [], PASSWORD), ("two", ["--recovery"], recovery)):
        env = {"KRYV_HOME": str(SHOP.parent / name)}
        kryv("import", *option, str(backup), answers=[secret], env=env)
        kryv("unlock", answers=[PASSWORD], env=env)
        check("my shop" in kryv("project", "list", env=env), "the project is not there")
        kryv("lock", env=env)
    kryv("lock")


display = subprocess.Popen(["Xvfb", ":77", "-screen", "0", "1280x800x24", "-nolisten", "tcp"], stderr=subprocess.DEVNULL)
os.environ["DISPLAY"] = ":77"
os.environ.pop("WAYLAND_DISPLAY", None)
wait(lambda: Path("/tmp/.X11-unix/X77").exists(), "there is no display")
manager = subprocess.Popen(["openbox"], stderr=subprocess.DEVNULL)
# A desktop does this when it starts. Without it, the portal of the session fails, and every program with GTK waits
# 25 seconds for it.
subprocess.run(["dbus-update-activation-environment", "--systemd", "DISPLAY"], check=True)
subprocess.run(["systemctl", "--user", "restart", "xdg-desktop-portal"], check=False)
app = None


@step("the application opens the vault of the command")
def _():
    global app
    app = subprocess.Popen([APP], stdout=open(OUT / "app.log", "w"), stderr=subprocess.STDOUT)
    window = wait(windows, "there is no window")[0]
    time.sleep(4)
    shot("1-locked")
    subprocess.run(["xdotool", "windowfocus", "--sync", window], check=True)
    type_in(PASSWORD)
    key("Return")
    time.sleep(4)
    shot("2-unlocked")
    kryv("status")


@step("a second start shows the first one and ends")
def _():
    again = subprocess.run([APP], timeout=20, capture_output=True)
    check(again.returncode == 0, f"it returned {again.returncode}")
    check(app.poll() is None, "the first one ended")
    check(len(windows()) == 1, "there are two windows")


@step("the memory of the application is closed to other programs of the user")
def _():
    pids = subprocess.run(["pgrep", "-x", "kryv-app"], capture_output=True, text=True).stdout.split()
    for pid in pids:
        try:
            open(f"/proc/{pid}/mem", "rb").close()
        except PermissionError:
            continue
        raise AssertionError("it can be read")
    check(pids, "there is no process")


@step("--quit closes the application")
def _():
    subprocess.run([APP, "--quit"], timeout=20, check=True)
    check(app.wait(timeout=10) == 0, "it ended with an error")
    check(not windows(), "the window is still there")


@step("closing the window ends the application")
def _():
    global app
    app = subprocess.Popen([APP], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    window = wait(windows, "there is no window")[0]
    time.sleep(2)
    subprocess.run(["xdotool", "windowfocus", "--sync", window, "key", "alt+F4"], check=True)
    check(app.wait(timeout=15) == 0, "it ended with an error")


@step("without a vault, it offers to create one")
def _():
    global app
    app = subprocess.Popen([APP], env={**os.environ, "KRYV_HOME": str(SHOP.parent / "empty")}, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    wait(windows, "there is no window")
    time.sleep(3)
    shot("3-first-run")
    subprocess.run([APP, "--quit"], timeout=20, check=True)
    app.wait(timeout=10)


if app and app.poll() is None:
    app.terminate()
for process in (manager, display):
    process.terminate()
kryv("lock")
shutil.rmtree(SHOP.parent)
shutil.rmtree(DATA)
say(f"{failed} failed")
(OUT / "results.txt").write_text("\n".join(lines) + "\n")
sys.exit(1 if failed else 0)
