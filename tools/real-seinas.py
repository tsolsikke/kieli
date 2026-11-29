#!/usr/bin/env python3
"""本物の Seinas(入れ子)に kieli-wayland をつなぎ、第 2 段階の 2-1 の完了条件を確かめる。

使い方:
    python3 -I tools/real-seinas.py --seinas DIR [--kieli PATH]

DIR は、Seinas のリポジトリを clone し、決まったコミットで次をビルドした所(Seinas の作業中のフォルダは使わない):
    cargo build --locked -p seinas-standalone -p seinas -p seinas-test-clients
    tools/fetch-fonts.sh
PATH は、確かめる kieli-wayland(既定は target/debug/kieli-wayland)。

組み立て(Windows の側の画面もキーも使わない):
    seinas-standalone(fake screen、テスト用の入力インターフェース、IME のためのソケットを開かない)
      └ seinas(入れ子。IME のためのソケット seinas-0-ime を開く)
          ├ test-client window --keyboard(キーを書き出すウィンドウ)
          └ kieli-wayland(seinas-0-ime へつなぐ)
キーは、親のテスト用の入力インターフェースから送る。親は、入れ子の Seinas のウィンドウにキーボードのフォーカスを渡す。
親は IME のためのソケットを開かないので、緊急解除のキー(Alt+Shift+F12)を予約せず、入れ子へ渡す。

確かめること(docs/stage2-design.md の 7 の 2-1):
    1. キーが変わらずに届く(押下と解放の組。Shift を押しながらのキーも)。キーが kieli-wayland を通ること
       (kieli-wayland を SIGSTOP で止めている間は届かず、SIGCONT で動かし直すと届く)
    2. 2 つ目の kieli-wayland は unavailable で終わる(終わりの値 12)
    3. 緊急解除で kieli-wayland が終わり(終わりの値 13)、次のキーが直接届く
    4. kieli-wayland のログは決まった文だけ(C14 の最初の形)
終わりの値:0 は全部通った、1 は落ちたものがある。始めた子のプロセスは、終わるときに pid で止める。
"""

import argparse
import os
import queue
import re
import signal
import subprocess
import sys
import threading
import time
from pathlib import Path

WAIT = 15.0
KEY_A = 30
KEY_S = 31
KEY_X = 45
KEY_LEFT_SHIFT = 42
KEY_LEFT_ALT = 56
KEY_F12 = 88

ROOT = Path(__file__).resolve().parent.parent


class Lines:
    """子のプロセスの出力を、別のスレッドで 1 行ずつ読む。"""

    def __init__(self, stream):
        self.queue = queue.Queue()
        self.all = []
        thread = threading.Thread(target=self._read, args=(stream,), daemon=True)
        thread.start()

    def _read(self, stream):
        for raw in stream:
            line = raw.decode("utf-8", "replace").rstrip("\n")
            self.all.append(line)
            self.queue.put(line)

    def nothing_for(self, seconds):
        """seconds の間、キーの行が届かなければ True。"""
        deadline = time.monotonic() + seconds
        while True:
            left = deadline - time.monotonic()
            if left <= 0:
                return True
            try:
                line = self.queue.get(timeout=left)
            except queue.Empty:
                return True
            if line.startswith("window: key "):
                return False

    def next_matching(self, pattern, what):
        deadline = time.monotonic() + WAIT
        while True:
            left = deadline - time.monotonic()
            if left <= 0:
                raise Failure(f"{what}: 届かない")
            try:
                line = self.queue.get(timeout=left)
            except queue.Empty:
                raise Failure(f"{what}: 届かない")
            if re.match(pattern, line):
                return line


class Failure(Exception):
    pass


def wait_until(check, what):
    deadline = time.monotonic() + WAIT
    while time.monotonic() < deadline:
        if check():
            return
        time.sleep(0.05)
    raise Failure(f"{what}: 待ちきれない")


def git_head(path):
    return subprocess.run(
        ["git", "-C", str(path), "rev-parse", "--short=7", "HEAD"],
        capture_output=True, text=True, check=True,
    ).stdout.strip()


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--seinas", required=True, type=Path)
    parser.add_argument("--kieli", type=Path, default=ROOT / "target/debug/kieli-wayland")
    args = parser.parse_args()
    seinas_dir = args.seinas.resolve()
    kieli = args.kieli.resolve()
    bins = seinas_dir / "target/debug"
    fonts = seinas_dir / "target/fonts"

    work = ROOT / "target/real-seinas" / f"{time.strftime('%Y%m%d-%H%M%S')}-{os.getpid()}"
    work.mkdir(parents=True)
    print(f"kieli: {git_head(ROOT)}(作業ツリーの変更は {'あり' if dirty(ROOT) else 'なし'})、kieli-wayland: {kieli}")
    print(f"seinas: {git_head(seinas_dir)}({seinas_dir})")
    print(f"作業用の場所: {work}")

    started = []

    def start(name, command, env, stdin=None, stdout=None, stderr=None):
        process = subprocess.Popen(command, env=env, stdin=stdin, stdout=stdout, stderr=stderr)
        started.append((name, process))
        print(f"起動: {name}(pid {process.pid})")
        return process

    base_env = {
        "PATH": os.environ.get("PATH", "/usr/bin:/bin"),
        "XDG_RUNTIME_DIR": str(work),
        "XDG_CONFIG_HOME": str(work),
        "XDG_DATA_HOME": str(work / "no-data"),
    }
    results = []
    try:
        parent_log = open(work / "parent.log", "wb")
        parent = start(
            "seinas-standalone(親)",
            [str(bins / "seinas-standalone"), "--test-input", "--no-ime-socket",
             "--fake", "640x480", "--socket", str(work / "wl"), "--fonts", str(fonts)],
            base_env, stdin=subprocess.PIPE, stderr=parent_log,
        )

        def key(code, pressed):
            parent.stdin.write(f"key {code} {'press' if pressed else 'release'}\n".encode())
            parent.stdin.flush()

        wait_until(lambda: (work / "wl").exists(), "親のソケット")
        nested_log = open(work / "nested.log", "wb")
        start(
            "seinas(入れ子)",
            [str(bins / "seinas"), "--fonts", str(fonts)],
            dict(base_env, WAYLAND_DISPLAY=str(work / "wl")), stderr=nested_log,
        )
        wait_until(lambda: (work / "seinas-0").exists() and (work / "seinas-0-ime").exists(),
                   "入れ子のソケット")

        window = start(
            "test-client window",
            [str(bins / "test-client"), "window", "--keyboard", "--title", "kieli"],
            dict(base_env, WAYLAND_DISPLAY=str(work / "seinas-0")),
            stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL,
        )
        lines = Lines(window.stdout)
        lines.next_matching(r"window: drawn", "ウィンドウの描画")
        lines.next_matching(r"window: keyboard enter", "ウィンドウのフォーカス")

        ime_env = dict(base_env, WAYLAND_DISPLAY=str(work / "seinas-0-ime"))
        kieli_log = open(work / "kieli.log", "wb")
        first = start("kieli-wayland", [str(kieli)], ime_env, stderr=kieli_log)
        wait_until(lambda: b"the input method is ready" in (work / "kieli.log").read_bytes(),
                   "kieli-wayland の準備")

        # 1. キーが変わらずに届く。
        def expect_key(code, pressed, what):
            state = "pressed" if pressed else "released"
            lines.next_matching(rf"window: key {code} {state}$", what)

        key(KEY_A, True)
        key(KEY_A, False)
        expect_key(KEY_A, True, "A の押下")
        expect_key(KEY_A, False, "A の解放")
        key(KEY_LEFT_SHIFT, True)
        key(KEY_A, True)
        key(KEY_A, False)
        key(KEY_LEFT_SHIFT, False)
        expect_key(KEY_LEFT_SHIFT, True, "Shift の押下")
        expect_key(KEY_A, True, "Shift+A の押下")
        expect_key(KEY_A, False, "Shift+A の解放")
        expect_key(KEY_LEFT_SHIFT, False, "Shift の解放")
        results.append(("キーが変わらずに届く(押下と解放の組、Shift+A)", True))

        # 1b. キーが kieli-wayland を通っていること:kieli-wayland を止めている間はウィンドウに届かず、
        # 動かし直すと届く(直接の道なら、止めていても届く)。
        os.kill(first.pid, signal.SIGSTOP)
        key(KEY_S, True)
        key(KEY_S, False)
        held = lines.nothing_for(0.5)
        os.kill(first.pid, signal.SIGCONT)
        expect_key(KEY_S, True, "動かし直した後の S の押下")
        expect_key(KEY_S, False, "動かし直した後の S の解放")
        results.append(("キーは kieli-wayland を通る(止めている間は届かず、動かし直すと届く)", held))

        # 2. 2 つ目は unavailable で終わる。
        second_log = open(work / "kieli-second.log", "wb")
        second = start("kieli-wayland(2 つ目)", [str(kieli)], ime_env, stderr=second_log)
        code = second.wait(timeout=WAIT)
        results.append((f"2 つ目は unavailable で終わる(終わりの値 {code})", code == 12))

        # 3. 緊急解除で終わり、次のキーが直接届く。
        for code_ in (KEY_LEFT_ALT, KEY_LEFT_SHIFT, KEY_F12):
            key(code_, True)
        for code_ in (KEY_F12, KEY_LEFT_SHIFT, KEY_LEFT_ALT):
            key(code_, False)
        code = first.wait(timeout=WAIT)
        released = b"released with the emergency key" in (work / "nested.log").read_bytes()
        results.append((f"緊急解除で終わる(終わりの値 {code}、入れ子のログに解除の行が{'ある' if released else '無い'})",
                        code == 13 and released))
        key(KEY_X, True)
        key(KEY_X, False)
        expect_key(KEY_X, True, "解除の後の X の押下")
        expect_key(KEY_X, False, "解除の後の X の解放")
        results.append(("解除の後のキーが直接届く", True))

        # 4. ログは決まった文だけ。
        known = known_messages()
        logs = (work / "kieli.log").read_text() + (work / "kieli-second.log").read_text()
        unknown = [line for line in logs.splitlines() if not is_known(line, known)]
        results.append((f"kieli-wayland のログは決まった文だけ({len(logs.splitlines())} 行)", not unknown))
        for line in unknown:
            print(f"  決まった文でない行: {line}")
    except (Failure, subprocess.TimeoutExpired) as error:
        results.append((f"途中で止まった: {error}", False))
    finally:
        for name, process in reversed(started):
            if process.poll() is None:
                process.terminate()
                try:
                    process.wait(timeout=5)
                except subprocess.TimeoutExpired:
                    process.kill()
                    process.wait()
                print(f"止めた: {name}(pid {process.pid})")

    ok = all(passed for _, passed in results)
    for text, passed in results:
        print(f"{'ok' if passed else 'NG'}  {text}")
    print("全部通った" if ok else "落ちたものがある")
    return 0 if ok else 1


def dirty(path):
    return bool(subprocess.run(["git", "-C", str(path), "status", "--porcelain"],
                               capture_output=True, text=True).stdout.strip())


def known_messages():
    """kieli-wayland の log.rs の、決まった文の一覧。"""
    source = (ROOT / "crates/kieli-wayland/src/log.rs").read_text()
    body = source[source.index("pub fn text(self)"):]
    return re.findall(r'=>\s*\{?\s*"([^"]+)"', body)


def is_known(line, known):
    if not line.startswith("kieli-wayland: "):
        return False
    text = line[len("kieli-wayland: "):]
    if text in known:
        return True
    match = re.fullmatch(r"(.*) \([A-Za-z]+\)", text)
    return bool(match) and match.group(1) in known


if __name__ == "__main__":
    sys.exit(main())
