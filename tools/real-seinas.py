#!/usr/bin/env python3
"""本物の Seinas(入れ子)に kieli-wayland をつなぎ、第 2 段階の完了条件を確かめる。

使い方:
    python3 -I tools/real-seinas.py --seinas DIR [--kieli PATH] [--scenario passthrough|text-input|all]

DIR は、Seinas のリポジトリを clone し、決まったコミットで次をビルドした所(Seinas の作業中のフォルダは使わない):
    cargo build --locked -p seinas-standalone -p seinas -p seinas-test-clients
    tools/fetch-fonts.sh
PATH は、確かめる kieli-wayland(既定は target/debug/kieli-wayland)。

組み立て(Windows の側の画面もキーも使わない):
    seinas-standalone(fake screen、テスト用の入力インターフェース、IME のためのソケットを開かない)
      └ seinas(入れ子。IME のためのソケット seinas-0-ime を開く)
          ├ test-client window(--keyboard か --text-input。届いたものを書き出すウィンドウ)
          └ kieli-wayland(seinas-0-ime へつなぐ)
キーは、親のテスト用の入力インターフェースから送る。親は、入れ子の Seinas のウィンドウにキーボードのフォーカスを渡す。
親は IME のためのソケットを開かないので、緊急解除のキー(Alt+Shift+F12)を予約せず、入れ子へ渡す。

passthrough(docs/stage2-design.md の 7 の 2-1):
    1. キーが変わらずに届く(押下と解放の組。Shift を押しながらのキーも)。キーが kieli-wayland を通ること
       (kieli-wayland を SIGSTOP で止めている間は届かず、SIGCONT で動かし直すと届く)
    2. 2 つ目の kieli-wayland は unavailable で終わる(終わりの値 12)
    3. 緊急解除で kieli-wayland が終わり(終わりの値 13)、次のキーが直接届く
    4. kieli-wayland のログは決まった文だけ(C14 の最初の形)
text-input(7 の 2-3。テスト用のアプリ test-client window --text-input で):
    C12・C1・C2・C3・C6・C5(C8 は、テスト用のアプリに content_type の口ができてから)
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
KEY_ESC = 1
KEY_BACKSPACE = 14
KEY_Y = 21
KEY_I = 23
KEY_ENTER = 28
KEY_LEFT_CTRL = 29
KEY_A = 30
KEY_S = 31
KEY_K = 37
KEY_ZENKAKU_HANKAKU = 41
KEY_LEFT_SHIFT = 42
KEY_X = 45
KEY_LEFT_ALT = 56
KEY_SPACE = 57
KEY_F6 = 64
KEY_F7 = 65
KEY_F12 = 88
KEY_LEFT = 105

ROOT = Path(__file__).resolve().parent.parent


class Failure(Exception):
    pass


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

    def nothing_for(self, seconds, pattern=r"window: key "):
        """seconds の間、pattern に合う行が届かなければ True。"""
        deadline = time.monotonic() + seconds
        while True:
            left = deadline - time.monotonic()
            if left <= 0:
                return True
            try:
                line = self.queue.get(timeout=left)
            except queue.Empty:
                return True
            if re.match(pattern, line):
                return False

    def until(self, pattern, what):
        """pattern に合う行が届くまで読み、それまでの行(合った行を含む)を返す。"""
        deadline = time.monotonic() + WAIT
        seen = []
        while True:
            left = deadline - time.monotonic()
            if left <= 0:
                raise Failure(f"{what}: 届かない(届いた行: {seen[-8:]})")
            try:
                line = self.queue.get(timeout=left)
            except queue.Empty:
                raise Failure(f"{what}: 届かない(届いた行: {seen[-8:]})")
            seen.append(line)
            if re.match(pattern, line):
                return seen

    def next_matching(self, pattern, what):
        return self.until(pattern, what)[-1]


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


def dirty(path):
    return bool(subprocess.run(["git", "-C", str(path), "status", "--porcelain"],
                               capture_output=True, text=True).stdout.strip())


class Bench:
    """親の seinas-standalone・入れ子の seinas・ウィンドウ・kieli-wayland を起こし、終わるときに pid で止める。"""

    def __init__(self, seinas_dir, kieli, name):
        self.bins = seinas_dir / "target/debug"
        self.fonts = seinas_dir / "target/fonts"
        self.kieli = kieli
        self.work = ROOT / "target/real-seinas" / f"{time.strftime('%Y%m%d-%H%M%S')}-{os.getpid()}-{name}"
        self.work.mkdir(parents=True)
        self.started = []
        self.env = {
            "PATH": os.environ.get("PATH", "/usr/bin:/bin"),
            "XDG_RUNTIME_DIR": str(self.work),
            "XDG_CONFIG_HOME": str(self.work),
            "XDG_DATA_HOME": str(self.work / "no-data"),
        }
        print(f"[{name}] 作業用の場所: {self.work}")

    def start(self, name, command, env, stdin=None, stdout=None, stderr=None):
        process = subprocess.Popen(command, env=env, stdin=stdin, stdout=stdout, stderr=stderr)
        self.started.append((name, process))
        print(f"起動: {name}(pid {process.pid})")
        return process

    def compositors(self):
        self.parent = self.start(
            "seinas-standalone(親)",
            [str(self.bins / "seinas-standalone"), "--test-input", "--no-ime-socket",
             "--fake", "640x480", "--socket", str(self.work / "wl"), "--fonts", str(self.fonts)],
            self.env, stdin=subprocess.PIPE, stderr=open(self.work / "parent.log", "wb"),
        )
        wait_until(lambda: (self.work / "wl").exists(), "親のソケット")
        self.start(
            "seinas(入れ子)",
            [str(self.bins / "seinas"), "--fonts", str(self.fonts)],
            dict(self.env, WAYLAND_DISPLAY=str(self.work / "wl")),
            stderr=open(self.work / "nested.log", "wb"),
        )
        wait_until(lambda: (self.work / "seinas-0").exists() and (self.work / "seinas-0-ime").exists(),
                   "入れ子のソケット")

    def key(self, code, pressed):
        self.parent.stdin.write(f"key {code} {'press' if pressed else 'release'}\n".encode())
        self.parent.stdin.flush()

    def tap(self, *codes):
        for code in codes:
            self.key(code, True)
            self.key(code, False)

    def switch_window(self):
        # 入れ子の Seinas のウィンドウの切り替え。Alt+Tab は親(seinas-standalone)が使うので、入れ子では Alt+F6
        # (Seinas の docs/config.md の、入れ子の構成の既定)。
        self.key(KEY_LEFT_ALT, True)
        self.tap(KEY_F6)
        self.key(KEY_LEFT_ALT, False)

    def window(self, title, mode):
        process = self.start(
            f"test-client window {mode}({title})",
            [str(self.bins / "test-client"), "window", mode, "--title", title],
            dict(self.env, WAYLAND_DISPLAY=str(self.work / "seinas-0")),
            stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL,
        )
        lines = Lines(process.stdout)
        lines.next_matching(r"window: drawn", f"{title} の描画")
        lines.next_matching(r"window: keyboard enter", f"{title} のフォーカス")
        return lines

    def start_kieli(self, name="kieli-wayland", log="kieli.log"):
        ime_env = dict(self.env, WAYLAND_DISPLAY=str(self.work / "seinas-0-ime"))
        return self.start(name, [str(self.kieli)], ime_env, stderr=open(self.work / log, "wb"))

    def wait_ready(self, log="kieli.log"):
        wait_until(lambda: b"the input method is ready" in (self.work / log).read_bytes(),
                   "kieli-wayland の準備")

    def stop_all(self):
        for name, process in reversed(self.started):
            if process.poll() is None:
                process.terminate()
                try:
                    process.wait(timeout=5)
                except subprocess.TimeoutExpired:
                    process.kill()
                    process.wait()
                print(f"止めた: {name}(pid {process.pid})")

    def log_check(self, logs):
        known = known_messages()
        text = "".join((self.work / log).read_text() for log in logs)
        unknown = [line for line in text.splitlines() if not is_known(line, known)]
        for line in unknown:
            print(f"  決まった文でない行: {line}")
        return (f"kieli-wayland のログは決まった文だけ({len(text.splitlines())} 行)", not unknown)


def passthrough(bench, results):
    bench.compositors()
    lines = bench.window("kieli", "--keyboard")
    first = bench.start_kieli()
    bench.wait_ready()

    def expect_key(code, pressed, what):
        state = "pressed" if pressed else "released"
        lines.next_matching(rf"window: key {code} {state}$", what)

    # 1. キーが変わらずに届く。
    bench.tap(KEY_A)
    expect_key(KEY_A, True, "A の押下")
    expect_key(KEY_A, False, "A の解放")
    bench.key(KEY_LEFT_SHIFT, True)
    bench.tap(KEY_A)
    bench.key(KEY_LEFT_SHIFT, False)
    expect_key(KEY_LEFT_SHIFT, True, "Shift の押下")
    expect_key(KEY_A, True, "Shift+A の押下")
    expect_key(KEY_A, False, "Shift+A の解放")
    expect_key(KEY_LEFT_SHIFT, False, "Shift の解放")
    results.append(("キーが変わらずに届く(押下と解放の組、Shift+A)", True))

    # 1b. キーが kieli-wayland を通っていること:止めている間はウィンドウに届かず、動かし直すと届く。
    os.kill(first.pid, signal.SIGSTOP)
    bench.tap(KEY_S)
    held = lines.nothing_for(0.5)
    os.kill(first.pid, signal.SIGCONT)
    expect_key(KEY_S, True, "動かし直した後の S の押下")
    expect_key(KEY_S, False, "動かし直した後の S の解放")
    results.append(("キーは kieli-wayland を通る(止めている間は届かず、動かし直すと届く)", held))

    # 2. 2 つ目は unavailable で終わる。
    second = bench.start_kieli("kieli-wayland(2 つ目)", "kieli-second.log")
    code = second.wait(timeout=WAIT)
    results.append((f"2 つ目は unavailable で終わる(終わりの値 {code})", code == 12))

    # 3. 緊急解除で終わり、次のキーが直接届く。
    for code_ in (KEY_LEFT_ALT, KEY_LEFT_SHIFT, KEY_F12):
        bench.key(code_, True)
    for code_ in (KEY_F12, KEY_LEFT_SHIFT, KEY_LEFT_ALT):
        bench.key(code_, False)
    code = first.wait(timeout=WAIT)
    released = b"released with the emergency key" in (bench.work / "nested.log").read_bytes()
    results.append((f"緊急解除で終わる(終わりの値 {code}、入れ子のログに解除の行が{'ある' if released else '無い'})",
                    code == 13 and released))
    bench.tap(KEY_X)
    expect_key(KEY_X, True, "解除の後の X の押下")
    expect_key(KEY_X, False, "解除の後の X の解放")
    results.append(("解除の後のキーが直接届く", True))

    # 4. ログは決まった文だけ。
    results.append(bench.log_check(["kieli.log", "kieli-second.log"]))


def text_input(bench, results):
    bench.compositors()
    # text-input を使わないウィンドウを先に出し、kieli-wayland をつなぐ。
    plain = bench.window("plain", "--keyboard")
    kieli = bench.start_kieli()
    bench.wait_ready()

    # C12:入力欄の外では変換せず、キーはそのまま届く。切り替えのキー(半角/全角)だけは消費する。
    bench.tap(KEY_A)
    plain.next_matching(r"window: key 30 pressed$", "C12 の A")
    bench.tap(KEY_ZENKAKU_HANKAKU)
    bench.tap(KEY_X)
    lines = plain.until(r"window: key 45 pressed$", "C12 の X")
    consumed = not any(line.startswith("window: key 41 ") for line in lines)
    results.append(("C12 入力欄の外では、キーがそのまま届き、半角/全角だけは消費される", consumed))

    # text-input を使うウィンドウ A を出す(フォーカスが移る)。
    a = bench.window("A", "--text-input")
    a.next_matching(r"window: text-input enter", "A の text-input enter")
    time.sleep(0.3)

    # C12 の続き:欄の外で切り替えたモード(ひらがな)のまま、入力欄で変換する。
    bench.tap(KEY_A)
    a.next_matching(r"window: preedit あ$", "C12 の続き:A の未確定文字「あ」")
    bench.tap(KEY_ENTER)
    a.next_matching(r"window: applied commit あ$", "C12 の続き:A の確定「あ」")
    results.append(("C12 欄の外で切り替えたモードで、入力欄に入ってから変換する", True))

    # C1:ローマ字が未確定文字になり、Enter で確定する。
    bench.tap(KEY_K)
    a.next_matching(r"window: preedit ｋ$", "C1 の「ｋ」")
    bench.tap(KEY_A)
    a.next_matching(r"window: preedit か$", "C1 の「か」")
    bench.tap(KEY_ENTER)
    lines = a.until(r"window: applied commit か$", "C1 の確定「か」")
    no_keys = not any(line.startswith("window: key ") for line in lines)
    results.append(("C1 ローマ字が未確定文字になり、Enter で確定する(使ったキーはアプリに届かない)", no_keys))

    # C2:Backspace(保留から)と Esc。
    bench.tap(KEY_K, KEY_Y)
    a.next_matching(r"window: preedit ｋｙ$", "C2 の「ｋｙ」")
    bench.tap(KEY_BACKSPACE)
    a.next_matching(r"window: preedit ｋ$", "C2 の Backspace の後の「ｋ」")
    bench.tap(KEY_A)
    a.next_matching(r"window: preedit か$", "C2 の「か」")
    bench.tap(KEY_ESC)
    a.next_matching(r"window: preedit ?$", "C2 の Esc の後の空の未確定文字")
    results.append(("C2 Backspace は保留から消し、Esc で取り消す", True))

    # C3:文字を出さないキーで、直接の道に戻らない(その後も変換が続く)。
    bench.tap(KEY_A)
    a.next_matching(r"window: preedit あ$", "C3 の「あ」")
    bench.tap(KEY_F7, KEY_SPACE, KEY_LEFT)
    quiet = a.nothing_for(0.5, r"window: (key (65|57|105) |preedit|commit)")
    bench.tap(KEY_ENTER)
    a.next_matching(r"window: applied commit あ$", "C3 の確定「あ」")
    results.append(("C3 F7・Space・左は何も起こさず、その後も変換が続く", quiet))

    # C6:確定してから渡す順。Ctrl+A で、確定がアプリに効いてから、キーが届く。
    bench.tap(KEY_A)
    a.next_matching(r"window: preedit あ$", "C6 の「あ」")
    bench.key(KEY_LEFT_CTRL, True)
    bench.tap(KEY_A)
    bench.key(KEY_LEFT_CTRL, False)
    lines = a.until(r"window: key 30 pressed$", "C6 の Ctrl+A")
    applied = [i for i, line in enumerate(lines) if line == "window: applied commit あ"]
    in_order = bool(applied) and applied[0] < len(lines) - 1
    results.append((f"C6 確定(applied commit)がキー(key 30)より先にアプリに届く(届いた順: {lines[-6:]})", in_order))

    # C5:フォーカスの切り替えで取り消し、モードを引き継ぐ。
    bench.tap(KEY_A)
    a.next_matching(r"window: preedit あ$", "C5 の A の「あ」")
    b = bench.window("B", "--text-input")
    a.next_matching(r"window: reset preedit", "C5 の A の取り消し")
    b.next_matching(r"window: text-input enter", "B の text-input enter")
    time.sleep(0.3)
    bench.tap(KEY_I)
    b.next_matching(r"window: preedit い$", "C5 の B の「い」(モードを引き継ぐ)")
    a_quiet = a.nothing_for(0.3, r"window: (preedit|commit)")
    bench.switch_window()
    b.next_matching(r"window: reset preedit", "C5 の B の取り消し(Alt+F6)")
    a.next_matching(r"window: text-input enter", "C5 の A の text-input enter(Alt+F6)")
    time.sleep(0.3)
    bench.tap(KEY_K, KEY_A, KEY_ENTER)
    lines = a.until(r"window: applied commit か$", "C5 の A の確定「か」")
    b_quiet = b.nothing_for(0.3, r"window: (preedit|commit)")
    stale = any("い" in line for line in lines)
    results.append(("C5 フォーカスを変えると取り消し、モードを引き継ぎ、前の欄への応答が新しい欄に入らない",
                    a_quiet and b_quiet and not stale))

    kieli.terminate()
    kieli.wait(timeout=WAIT)
    results.append(bench.log_check(["kieli.log"]))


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


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--seinas", required=True, type=Path)
    parser.add_argument("--kieli", type=Path, default=ROOT / "target/debug/kieli-wayland")
    parser.add_argument("--scenario", choices=["passthrough", "text-input", "all"], default="all")
    args = parser.parse_args()
    seinas_dir = args.seinas.resolve()
    kieli = args.kieli.resolve()
    print(f"kieli: {git_head(ROOT)}(作業ツリーの変更は {'あり' if dirty(ROOT) else 'なし'})、kieli-wayland: {kieli}")
    print(f"seinas: {git_head(seinas_dir)}({seinas_dir})")

    scenarios = {"passthrough": passthrough, "text-input": text_input}
    names = list(scenarios) if args.scenario == "all" else [args.scenario]
    results = []
    for name in names:
        bench = Bench(seinas_dir, kieli, name)
        try:
            scenarios[name](bench, results)
        except (Failure, subprocess.TimeoutExpired) as error:
            results.append((f"[{name}] 途中で止まった: {error}", False))
        finally:
            bench.stop_all()

    ok = all(passed for _, passed in results)
    for text, passed in results:
        print(f"{'ok' if passed else 'NG'}  {text}")
    print("全部通った" if ok else "落ちたものがある")
    return 0 if ok else 1


if __name__ == "__main__":
    sys.exit(main())
