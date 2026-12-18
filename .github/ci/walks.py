#!/usr/bin/env python3
"""Runs the walks of pwq.json's `verify` phase on a CI runner.

pwq.json stays the one source: every line of `verify` runs unchanged under
bash with PWQ_TREE set, except the walker calls (`.../walk/walk.sh ...`). The
walker needs X11 input and capture helpers that the public Dark Factory
snapshot does not carry, so this runner launches the game itself, the way
walk.sh does for a queue walk:

- a scripted walk (only `sleep:` and `shot:` steps) runs whole, then its
  checks run;
- a walk with input steps (keys, mouse) runs as a start-up smoke only: the
  game starts with the walk's flags, logs its ready line, is captured once and
  quits by its playtest shortcut. Its input steps and checks are not run.

`-A` walks run through the snapshot's `audio.py` (DF_FACTORY), which records
the game on a private null sink, as walk.sh does. Run under an X server
(xvfb-run); needs xdotool and ImageMagick's `import`.
"""
import argparse
from dataclasses import dataclass, field
import getopt
import json
import os
from pathlib import Path
import re
import shlex
import signal
import subprocess
import sys
import time

WALKER = "/integrations/roadside/walk/walk.sh"
AUDIO_CAPTURE = "integrations/roadside/walk/audio.py"
WALKER_OPTIONS = "t:x:y:z:k:H:e:i:s:AVWfgd:S:c:b:T:r:F:"
SUPPORTED_OPTIONS = {"-t", "-c", "-b", "-r", "-i", "-A", "-f"}
SCRIPTED_STEP = re.compile(r"(sleep:\d+(\.\d+)?|shot:[\w-]+)")
WALK_PATH = re.compile(r"/walk-([\w-]+)/")
QUIT_SHORTCUT = re.compile(r"Agent playtest quit shortcut: (\S+)")
READY_TIMEOUT_S = 300
QUIT_TIMEOUT_S = 60
XDOTOOL_TIMEOUT_S = 15
FIRST_FRAME_TIMEOUT_S = 30
POLL_S = 0.2


class WalkError(Exception):
    """A walk could not run, or the game failed during it."""


class PwqFormatError(Exception):
    """pwq.json holds a line this runner cannot place or launch faithfully."""


@dataclass
class WalkerCall:
    tag: str
    checkout: str
    binary: str
    ready: str
    steps: list[str]
    audio: bool
    frames: bool
    game_args: list[str]

    @property
    def scripted(self):
        return all(SCRIPTED_STEP.fullmatch(step) for step in self.steps)


@dataclass
class Walk:
    tag: str
    before: list[str] = field(default_factory=list)
    call: WalkerCall | None = None
    checks: list[str] = field(default_factory=list)


@dataclass
class Outcome:
    tag: str
    mode: str
    failures: list[str]
    seconds: float


def parse_walker_call(command):
    words = shlex.split(command)
    options, rest = getopt.getopt(words[1:], WALKER_OPTIONS)
    unsupported = {name for name, _ in options} - SUPPORTED_OPTIONS
    if unsupported:
        raise PwqFormatError(f"walker options {sorted(unsupported)} have no CI launch: {command}")
    return WalkerCall(**walker_fields(dict(options)), game_args=game_args_of(rest, command))


def walker_fields(options):
    return dict(tag=options["-t"], checkout=os.path.expandvars(options["-c"]), binary=options["-b"],
                ready=options["-r"], steps=options.get("-i", "").split(),
                audio="-A" in options, frames="-f" in options)


def game_args_of(rest, command):
    # pwq passes its own extra walker options through "$@"; CI passes none.
    if rest[:1] == ["$@"]:
        rest = rest[1:]
    if rest[:1] == ["--"]:
        return rest[1:]
    if rest:
        raise PwqFormatError(f"unexpected words {rest} in: {command}")
    return []


def walks_of(verify_lines):
    walks = {}
    for line in verify_lines:
        place_line(walks, line)
    for walk in walks.values():
        if walk.call is None:
            raise PwqFormatError(f"walk-{walk.tag} has checks but no walker call")
    return list(walks.values())


def place_line(walks, line):
    if WALKER in line:
        call = parse_walker_call(line)
        walk = walks.setdefault(call.tag, Walk(call.tag))
        if walk.call is not None:
            raise PwqFormatError(f"walk-{call.tag} is called twice")
        walk.call = call
        return
    match = WALK_PATH.search(line)
    if match is None:
        raise PwqFormatError(f"line names no walk: {line}")
    walk = walks.setdefault(match.group(1), Walk(match.group(1)))
    (walk.checks if walk.call else walk.before).append(line)


def run_shell(line):
    return subprocess.run(["bash", "-c", line]).returncode == 0


class Game:
    """One launch of a starter, as walk.sh launches it for a queue walk."""

    def __init__(self, call, out, settings):
        self.call, self.out, self.settings = call, out, settings
        self.log = out / "game.log"
        self.process = None

    def start(self):
        binary = Path(self.call.checkout) / self.call.binary
        if not os.access(binary, os.X_OK):
            raise WalkError(f"no executable {binary}: run the build job first")
        for folder in ("data", "config"):
            (self.out / folder).mkdir(parents=True, exist_ok=True)
        with self.log.open("w") as log:
            self.process = subprocess.Popen(self.command(binary), cwd=self.call.checkout, env=self.env(),
                                            stdout=log, stderr=subprocess.STDOUT, start_new_session=True)

    def command(self, binary):
        args = [*self.call.game_args, "--agent-playtest", *self.settings.game_args]
        if self.call.frames:
            args += ["--trace-frames", str(self.out / "frames.csv")]
        if not self.call.audio:
            return [str(binary), *args]
        capture = self.settings.factory / AUDIO_CAPTURE
        return [sys.executable, str(capture), str(self.out / "game.wav"), str(binary), *args]

    def env(self):
        env = {k: v for k, v in os.environ.items() if k not in ("WAYLAND_DISPLAY", "WAYLAND_SOCKET")}
        env.update(XDG_DATA_HOME=str(self.out / "data"), XDG_CONFIG_HOME=str(self.out / "config"),
                   BEVY_ASSET_ROOT=self.call.checkout)
        return env

    def wait_until_ready(self):
        deadline = time.monotonic() + READY_TIMEOUT_S
        while self.call.ready not in self.log_text():
            self.raise_if_exited("before its ready line")
            if time.monotonic() > deadline:
                raise WalkError(f"no '{self.call.ready}' after {READY_TIMEOUT_S} s")
            time.sleep(POLL_S)

    def raise_if_exited(self, when):
        status = self.process.poll()
        if status is not None:
            raise WalkError(f"the game exited ({status}) {when}")

    def wait_for_first_frame(self):
        """As walk.sh: the ready line can come before a frame reaches the window."""
        probe = self.out / ".first-frame.png"
        deadline = time.monotonic() + FIRST_FRAME_TIMEOUT_S
        while not self.shows_a_frame(probe):
            self.raise_if_exited("before its first frame")
            if time.monotonic() > deadline:
                raise WalkError(f"no nonblack frame within {FIRST_FRAME_TIMEOUT_S} s of the ready line")
            time.sleep(POLL_S)
        probe.unlink()

    def shows_a_frame(self, probe):
        grab(probe)
        measured = subprocess.run(["identify", "-format", "%[fx:maxima]", str(probe)],
                                  capture_output=True, text=True)
        if measured.returncode != 0:
            raise WalkError(f"identify could not read {probe.name}: {measured.stderr.strip()}")
        return float(measured.stdout) > 0

    def capture(self, name):
        self.raise_if_exited(f"before shot {name}")
        grab(self.out / f"{self.call.tag}-{name}.png")

    def quit(self):
        found = QUIT_SHORTCUT.search(self.log_text())
        if found is None:
            raise WalkError("the game did not log its agent playtest quit shortcut")
        self.raise_if_exited("before its quit shortcut")
        self.press(found.group(1))
        self.wait_for_exit(found.group(1))

    def press(self, key):
        # As the walker's `center-id:` and `key:K:0.2`: focus the game's window
        # (there is no window manager to do it), then hold the key 0.2 s
        # through XTEST. A key sent to a window instead (xdotool's window
        # stack) can name a window the server refuses.
        xdotool("windowfocus", "--sync", window_under_pointer())
        xdotool("keydown", key, "sleep", "0.2", "keyup", key)

    def wait_for_exit(self, key):
        try:
            status = self.process.wait(timeout=QUIT_TIMEOUT_S)
        except subprocess.TimeoutExpired as late:
            raise WalkError(f"the game did not quit within {QUIT_TIMEOUT_S} s of {key}") from late
        if status != 0:
            raise WalkError(f"the game exited {status} after {key}")

    def stop(self):
        if self.process and self.process.poll() is None:
            os.killpg(self.process.pid, signal.SIGKILL)
            self.process.wait()

    def log_text(self):
        return self.log.read_text(errors="replace") if self.log.exists() else ""

    def errors(self):
        lines = self.log_text().splitlines()
        return [line for line in lines if " ERROR" in line or "panicked" in line][:5]


def xdotool(*args):
    try:
        done = subprocess.run(["xdotool", *args], capture_output=True, text=True, timeout=XDOTOOL_TIMEOUT_S)
    except subprocess.TimeoutExpired as late:
        raise WalkError(f"xdotool {' '.join(args)} took over {XDOTOOL_TIMEOUT_S} s") from late
    if done.returncode != 0:
        raise WalkError(f"xdotool {' '.join(args)} failed: {done.stderr.strip()}")
    return done.stdout


def window_under_pointer():
    xdotool("mousemove", "640", "360")
    location = dict(line.split("=", 1) for line in xdotool("getmouselocation", "--shell").split())
    return location["WINDOW"]


def grab(png):
    if subprocess.run(["import", "-window", "root", str(png)]).returncode != 0:
        raise WalkError(f"capture of {png.name} failed")


@dataclass
class Settings:
    tree: Path
    factory: Path
    game_args: list[str]
    smoke_only: list[str]

    def export(self):
        """pwq.json's lines, the walker calls' `-c` included, expand these."""
        os.environ.update(PWQ_TREE=str(self.tree), DF_FACTORY=str(self.factory))


def play(call, out, settings, steps):
    game = Game(call, out, settings)
    try:
        game.start()
        game.wait_until_ready()
        game.wait_for_first_frame()
        run_steps(game, steps)
        game.quit()
    finally:
        game.stop()
        for line in game.errors():
            print(f"  log: {line}")


def run_steps(game, steps):
    for step in steps:
        kind, value = step.split(":", 1)
        if kind == "sleep":
            time.sleep(float(value))
        else:
            game.capture(value)


def run_walk(walk, settings):
    started = time.monotonic()
    whole = walk.call.scripted and walk.tag not in settings.smoke_only
    mode = "walk" if whole else "smoke"
    print(f"== walk-{walk.tag} ({mode})", flush=True)
    failures = [f"prepare: {line}" for line in walk.before if not run_shell(line)]
    out = settings.tree / "target/playtest" / f"walk-{walk.tag}"
    try:
        play(walk.call, out, settings, walk.call.steps if whole else ["shot:start"])
    except WalkError as error:
        failures.append(str(error))
    if mode == "walk":
        failures += [f"check: {line}" for line in walk.checks if not run_shell(line)]
    return Outcome(walk.tag, mode, failures, time.monotonic() - started)


def summary(outcomes):
    rows = ["| Walk | Mode | Result | Time |", "|---|---|---|---|"]
    for o in outcomes:
        result = "pass" if not o.failures else "FAIL: " + "; ".join(o.failures).replace("|", "\\|")
        rows.append(f"| {o.tag} | {o.mode} | {result} | {o.seconds:.0f} s |")
    note = ("\n`smoke`: the walk has key or mouse steps, which need the walker's X11 helpers, or the "
            "workflow names it with --smoke-only (see its header); the game started with its flags, "
            "was captured once and quit, and its checks did not run.\n")
    return "\n".join(rows) + "\n" + note


def publish(text):
    print(text)
    path = os.environ.get("GITHUB_STEP_SUMMARY")
    if path:
        with open(path, "a") as stream:
            stream.write(text)


def arguments():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--tree", type=Path, default=Path(os.environ.get("PWQ_TREE", ".")).resolve())
    parser.add_argument("--factory", type=Path, default=os.environ.get("DF_FACTORY"),
                        help="the Dark Factory checkout whose audio.py records -A walks")
    parser.add_argument("--smoke-only", action="append", default=[], metavar="TAG",
                        help="run this scripted walk as a start-up smoke: its checks cannot hold here")
    parser.add_argument("--game-arg", action="append", default=[], help="added to every game's flags")
    parser.add_argument("--only", nargs="*", help="run only these walk tags")
    return parser.parse_args()


def main():
    args = arguments()
    if args.factory is None:
        sys.exit("walks.py: set DF_FACTORY or --factory to the Dark Factory checkout")
    settings = Settings(args.tree, args.factory.resolve(), args.game_arg, args.smoke_only)
    settings.export()
    verify = json.loads((args.tree / "pwq.json").read_text())["phases"]["verify"]["run"]
    try:
        walks = walks_of(verify)
    except (PwqFormatError, getopt.GetoptError) as error:
        sys.exit(f"walks.py: {error}")
    unknown = set(args.smoke_only + (args.only or [])) - {walk.tag for walk in walks}
    if unknown:
        sys.exit(f"walks.py: pwq.json has no walks {sorted(unknown)}")
    chosen =[walk for walk in walks if not args.only or walk.tag in args.only]
    outcomes = [run_walk(walk, settings) for walk in chosen]
    publish(summary(outcomes))
    sys.exit(1 if any(o.failures for o in outcomes) else 0)


if __name__ == "__main__":
    main()
