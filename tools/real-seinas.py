#!/usr/bin/env python3
"""本物の Seinas(入れ子)に kieli-wayland をつなぎ、第 2 段階の完了条件を確かめる。

使い方:
    python3 -I tools/real-seinas.py --seinas DIR [--kieli PATH] [--scenario passthrough|text-input|repeat|failures|c8|c8-late|latency|gtk|foot|all]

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
    C12・C1・C2・C3・C6・C5(C8 は c8 の場面)
repeat(7 の 2-4。テスト用のアプリで。Seinas の repeat_info は 1 秒に 25 回、始めるまで 600 ms):
    a を押し続けると繰り返し、Backspace を押し続けると空で止まってアプリへ渡らない。左は繰り返さない。
    Shift を押しながら a を押し続け、途中で Shift を離すと、以後は「あ」になる(C9 の自動の部分)
failures(7 の 2-5。C7):
    未確定文字があり、キーを押し続けて繰り返している間に緊急解除すると、kieli-wayland は終わりの値 13 ですぐ終わり、
    アプリの未確定文字が消え、次のキーが直接届く。解除のすぐ後に手で起こし直すとつながる(unavailable が届くかを記録する)。
    入れ子の seinas を、控えた pid で止めると(SIGTERM。名前で探して止めない)、kieli-wayland は 13 で終わる。
    seinas と kieli-wayland を起こし直すと、また変換できる。
c8(7 の 2-6。C8。Seinas の main の 764ee1b 以降のテスト用のアプリ。--content-type と content-type の行が要る):
    kieli-wayland を先につないでから、パスワードの欄(password,hidden-text,sensitive-data)のアプリを起こす。ひらがなのモードでもキーがそのまま届き、
    未確定文字が出ない。ふつうの欄に戻すと、ひらがなで変換して確定する。もう一度パスワードの欄にすると、直接入力に戻る。
c8-late(7 の 2-6。C8 の逆の順):
    パスワードの欄のアプリを先に起こし、後から kieli-wayland をつなぐ。それでもパスワードの欄として扱われ、
    ひらがなのモードでキーがそのまま届く。ふつうの欄に戻すと、ひらがなで変換して確定する。
latency(7 の 2-6。C10。all には入れない):
    キーを送ってから、アプリに届くまでの時間を、Kieli が無いとき・Kieli の直接入力のモード・ひらがなのモード
    (未確定文字が届くまで)で 50 回ずつ測り、中央値などを出す。基準の値は運用者が決めるので、判定はしない。
apps(7 の 2-3。本物の text-input-v3 対応アプリ。WSL に foot と gtk-4-examples が要る):
    gtk4-demo(entry_undo の入力欄):C1・C2・C6(Ctrl+A と Ctrl+Left)。アプリの WAYLAND_DEBUG の記録で届いた順を確かめ、
        画面(fake screen の dump)を PNG にして残す(作業用の場所の shots/)。
    foot(端末。中で cat を raw のモードで動かし、端末へ届いたバイト列をファイルに書く):C1・C6(Ctrl+A と Ctrl+Left)
終わりの値:0 は全部通った、1 は落ちたものがある。始めた子のプロセスは、終わるときに pid で止める。
"""

import argparse
import os
import struct
import zlib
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
KEY_DELETE = 111
KEY_B = 48
KEY_C = 46
KEY_D = 32
KEY_E = 18
KEY_F = 33

ROOT = Path(__file__).resolve().parent.parent


class Failure(Exception):
    pass


class Lines:
    """子のプロセスの出力を、別のスレッドで 1 行ずつ読む。"""

    def __init__(self, stream):
        self.queue = queue.Queue()
        self.all = []
        # 読んだ時刻(単調時計)と行。遅れの測定(latency の場面)に使う。
        self.stamps = []
        thread = threading.Thread(target=self._read, args=(stream,), daemon=True)
        thread.start()

    def _read(self, stream):
        for raw in stream:
            line = raw.decode("utf-8", "replace").rstrip("\n")
            self.all.append(line)
            self.stamps.append((time.monotonic(), line))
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

    def until_quiet(self, seconds):
        """seconds の間なにも届かなくなるまで読み、読んだ行を返す。"""
        seen = []
        while True:
            try:
                seen.append(self.queue.get(timeout=seconds))
            except queue.Empty:
                return seen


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

    def compositors(self, size="640x480", dump=False):
        extra = ["--dump", str(self.work / "screen.ppm")] if dump else []
        self.parent = self.start(
            "seinas-standalone(親)",
            [str(self.bins / "seinas-standalone"), "--test-input", "--no-ime-socket",
             "--fake", size, *extra, "--socket", str(self.work / "wl"), "--fonts", str(self.fonts)],
            self.env, stdin=subprocess.PIPE, stderr=open(self.work / "parent.log", "wb"),
        )
        wait_until(lambda: (self.work / "wl").exists(), "親のソケット")
        self.start_nested()

    def start_nested(self, log="nested.log"):
        """入れ子の seinas を起こし、ソケットができるまで待つ。止めるときのために、起こしたプロセスを控える。"""
        self.nested = self.start(
            "seinas(入れ子)",
            [str(self.bins / "seinas"), "--fonts", str(self.fonts)],
            dict(self.env, WAYLAND_DISPLAY=str(self.work / "wl")),
            stderr=open(self.work / log, "wb"),
        )
        # 前の seinas を止めた後は、ソケットのファイルが残る(新しい seinas が同じ名前を取り直す)。ファイルがあるだけでは
        # 待ち受けているか分からないので、入れ子のログの「最初のフレーム」の行を待つ。
        wait_until(lambda: (self.work / "seinas-0").exists() and (self.work / "seinas-0-ime").exists()
                   and b"presented the first frame" in (self.work / log).read_bytes(),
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

    def window(self, title, mode, *extra):
        process = self.start(
            f"test-client window {mode}({title})",
            [str(self.bins / "test-client"), "window", mode, "--title", title, *extra],
            dict(self.env, WAYLAND_DISPLAY=str(self.work / "seinas-0")),
            stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL,
        )
        lines = Lines(process.stdout)
        lines.process = process
        lines.next_matching(r"window: drawn", f"{title} の描画")
        lines.next_matching(r"window: keyboard enter", f"{title} のフォーカス")
        return lines

    def start_kieli(self, name="kieli-wayland", log="kieli.log", extra_env=None):
        ime_env = dict(self.env, WAYLAND_DISPLAY=str(self.work / "seinas-0-ime"), **(extra_env or {}))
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


def repeat(bench, results):
    bench.compositors()
    a = bench.window("A", "--text-input")
    bench.start_kieli()
    bench.wait_ready()
    a.next_matching(r"window: text-input enter", "A の text-input enter")
    time.sleep(0.3)
    bench.tap(KEY_ZENKAKU_HANKAKU)

    # a を 1.6 秒押し続ける(600 ms の後、40 ms ごと。およそ 25 回の繰り返し)。
    bench.key(KEY_A, True)
    time.sleep(1.6)
    bench.key(KEY_A, False)
    time.sleep(0.3)
    lines = a.until_quiet(0.4)
    preedits = [line[len("window: preedit "):] for line in lines if line.startswith("window: preedit ")]
    grows = all(text == "あ" * (i + 1) for i, text in enumerate(preedits))
    results.append((f"[repeat] a を押し続けると繰り返す(未確定文字の更新 {len(preedits)} 回、1 字ずつ増える)",
                    len(preedits) >= 15 and grows))

    # Backspace を押し続けると、空になったら止まり、Backspace はアプリへ渡らない。
    bench.key(KEY_BACKSPACE, True)
    time.sleep(0.6 + 0.04 * len(preedits) + 1.0)
    bench.key(KEY_BACKSPACE, False)
    lines = a.until_quiet(0.4)
    preedits = [line[len("window: preedit "):] for line in lines if line.startswith("window: preedit ")]
    no_key = not any(line.startswith("window: key 14 ") for line in lines)
    results.append((f"[repeat] Backspace を押し続けると、空で止まり、アプリへ渡らない(最後の未確定文字 {preedits[-1:]!r})",
                    bool(preedits) and preedits[-1] == "" and no_key))

    # 未確定文字があるときの左は、押し続けても繰り返さない(何も届かない)。
    bench.tap(KEY_A)
    a.next_matching(r"window: preedit あ$", "左の前の「あ」")
    bench.key(KEY_LEFT, True)
    quiet = a.nothing_for(1.2, r"window: (preedit|commit|key 105 )")
    bench.key(KEY_LEFT, False)
    results.append(("[repeat] 未確定文字があるときの左は、押し続けても繰り返さない", quiet))
    bench.tap(KEY_ESC)
    a.next_matching(r"window: preedit ?$", "Esc の後の空の未確定文字")

    # Shift を押しながら a を押し続け、途中で Shift を離すと、以後は「あ」(決定 9 の案 Y)。
    bench.key(KEY_LEFT_SHIFT, True)
    bench.key(KEY_A, True)
    time.sleep(1.0)
    bench.key(KEY_LEFT_SHIFT, False)
    time.sleep(0.5)
    bench.key(KEY_A, False)
    lines = a.until_quiet(0.4)
    preedits = [line[len("window: preedit "):] for line in lines if line.startswith("window: preedit ")]
    last = preedits[-1] if preedits else ""
    switched = last.startswith("Ａ") and last.endswith("あ") and "Ａあ" in last
    results.append((f"[repeat] Shift を離すと、以後の繰り返しは「あ」になる(最後の未確定文字 {last!r})", switched))


def emergency_release(bench):
    for code in (KEY_LEFT_ALT, KEY_LEFT_SHIFT, KEY_F12):
        bench.key(code, True)
    for code in (KEY_F12, KEY_LEFT_SHIFT, KEY_LEFT_ALT):
        bench.key(code, False)


def failures(bench, results):
    """7 の 2-5(C7):緊急解除と、入れ子の seinas の再起動。"""
    bench.compositors()
    a = bench.window("A", "--text-input")
    first = bench.start_kieli()
    bench.wait_ready()
    a.next_matching(r"window: text-input enter", "A の text-input enter")
    time.sleep(0.3)
    bench.tap(KEY_ZENKAKU_HANKAKU)

    # 1. 未確定文字があり、a を押し続けて繰り返している間に、緊急解除する。
    bench.tap(KEY_K)
    a.next_matching(r"window: preedit ｋ$", "解除の前の「ｋ」")
    bench.key(KEY_A, True)
    a.next_matching(r"window: preedit かあ+$", "解除の前の繰り返し")
    released_at = time.monotonic()
    emergency_release(bench)
    code = first.wait(timeout=WAIT)
    took = time.monotonic() - released_at
    a.until(r"window: reset preedit$", "解除の後のアプリの未確定文字の取り消し")
    results.append((f"[failures] 未確定文字と繰り返しがあるときの緊急解除で、終わりの値 {code} で {took:.2f} 秒で終わり、"
                    "アプリの未確定文字が消える", code == 13 and took < 2.0))
    # 押し続けていた a を離す。押下はアプリに届いていないので、どう届くかを記録する。
    bench.key(KEY_A, False)
    after = a.until_quiet(0.5)
    print(f"  解除の後に a を離したときに、A に届いた行: {after}")
    bench.tap(KEY_X)
    lines = a.until(r"window: key 45 released$", "解除の後の X")
    paired = "window: key 45 pressed" in lines
    no_preedit = not any(line.startswith("window: preedit") and line != "window: preedit " for line in after + lines)
    results.append(("[failures] 解除の後は、次のキーが直接届き(押下と解放の組)、未確定文字が出ない", paired and no_preedit))

    # 2. 解除のすぐ後に、つなぎ直す(手で起こし直す形)。unavailable が届くかを記録する。
    tries = []
    second = None
    for attempt in range(5):
        log = f"kieli-again-{attempt}.log"
        process = bench.start_kieli(f"kieli-wayland(つなぎ直し {attempt + 1} 回目)", log)
        deadline = time.monotonic() + WAIT
        while time.monotonic() < deadline:
            if process.poll() is not None or b"the input method is ready" in (bench.work / log).read_bytes():
                break
            time.sleep(0.05)
        if process.poll() is None:
            tries.append("ready")
            second = (process, log)
            break
        tries.append(f"終わりの値 {process.returncode}")
        time.sleep(0.5)
    print(f"  解除の後のつなぎ直し: {tries}")
    results.append((f"[failures] 解除の後に手で起こし直すと、つながる(試した結果: {tries})", second is not None))
    if second is None:
        return
    a.next_matching(r"window: text-input enter", "つなぎ直した後の A の text-input enter")
    time.sleep(0.3)
    # 新しい kieli-wayland は、直接入力のモードから始まる(未確定文字もモードも持ち越さない)。
    bench.tap(KEY_A)
    a.next_matching(r"window: key 30 released$", "つなぎ直した後の直接入力の a")
    bench.tap(KEY_ZENKAKU_HANKAKU, KEY_K, KEY_A, KEY_ENTER)
    a.next_matching(r"window: applied commit か$", "つなぎ直した後の確定「か」")
    results.append(("[failures] つなぎ直した後は、直接入力から始まり、変換して確定できる", True))

    # 3. 入れ子の seinas を、控えた pid で止める(Seinas が落ちたときのまね)。
    nested = bench.nested
    print(f"止める: seinas(入れ子)(pid {nested.pid}。控えた pid へ SIGTERM)")
    os.kill(nested.pid, signal.SIGTERM)
    nested.wait(timeout=WAIT)
    print(f"止めた: seinas(入れ子)(pid {nested.pid}、終わりの値 {nested.returncode})")
    code = second[0].wait(timeout=WAIT)
    results.append((f"[failures] seinas が止まると、kieli-wayland は終わりの値 {code} で終わる", code == 13))
    left = [name for name in ("seinas-0", "seinas-0-ime") if (bench.work / name).exists()]
    print(f"  止めた後に残ったソケット: {left}")

    # 4. seinas を起こし直し、kieli-wayland を手で起こし直すと、また変換できる。
    #    この kieli-wayland は WAYLAND_DEBUG=1 で起こし、通信の中身がログに出ないことも見る(C14)。
    bench.start_nested("nested-again.log")
    a2 = bench.window("A2", "--text-input")
    third = bench.start_kieli("kieli-wayland(再起動の後。WAYLAND_DEBUG=1)", "kieli-restart.log",
                              {"WAYLAND_DEBUG": "1"})
    bench.wait_ready("kieli-restart.log")
    a2.next_matching(r"window: text-input enter", "再起動の後の A2 の text-input enter")
    time.sleep(0.3)
    bench.tap(KEY_ZENKAKU_HANKAKU, KEY_K, KEY_A)
    a2.next_matching(r"window: preedit か$", "再起動の後の「か」")
    bench.tap(KEY_ENTER)
    a2.next_matching(r"window: applied commit か$", "再起動の後の確定「か」")
    results.append(("[failures] seinas を起こし直し、kieli-wayland を手で起こし直すと、また変換できる", True))
    third.terminate()
    third.wait(timeout=WAIT)
    text = (bench.work / "kieli-restart.log").read_text()
    removed = "WAYLAND_DEBUG was set and has been removed" in text
    secret = any(word in text for word in ("か", "ｋ", "wl_", "preedit"))
    results.append((f"[failures] WAYLAND_DEBUG=1 で起こしても、通信の中身がログに出ず、外したことの 1 行が出る"
                    f"({len(text.splitlines())} 行)", removed and not secret))
    logs = ["kieli.log", "kieli-restart.log"] + [f"kieli-again-{i}.log" for i in range(len(tries))]
    results.append(bench.log_check(logs))


def say(lines, command):
    """テスト用のアプリの標準入力へ、1 行の指示を送る。"""
    lines.process.stdin.write(f"{command}\n".encode())
    lines.process.stdin.flush()


PASSWORD = "password,hidden-text,sensitive-data"


def c8(bench, results):
    """7 の 2-6(C8):パスワードの欄では直接入力になり、ふつうの欄に戻ると、元のモードで変換する。

    kieli-wayland を先につないでから、アプリを起こす。逆の順は c8_late で確かめる。
    """
    bench.compositors()
    bench.start_kieli()
    bench.wait_ready()
    p = bench.window("P", "--text-input", "--content-type", PASSWORD)
    p.next_matching(r"window: text-input enter", "P の text-input enter")
    time.sleep(0.3)
    # ひらがなにしてから、パスワードの欄で打つ。キーはそのままアプリへ届き、未確定文字は出ない。
    bench.tap(KEY_ZENKAKU_HANKAKU)
    bench.tap(KEY_A, KEY_K)
    lines = p.until(r"window: key 37 released$", "C8 のパスワードの欄の a と k")
    direct = ["window: key 30 pressed", "window: key 30 released", "window: key 37 pressed"]
    keys = [line for line in lines if line.startswith("window: key ")]
    no_preedit = not any(line.startswith("window: preedit") for line in lines)
    switch_consumed = not any(line.startswith("window: key 41 ") for line in lines)
    results.append((f"[c8] パスワードの欄では、ひらがなのモードでも、キーがそのまま届き、未確定文字が出ない(届いたキー: {keys})",
                    keys[:3] == direct and no_preedit and switch_consumed))
    # ふつうの欄に戻すと、元のモード(ひらがな)で変換する。
    say(p, "content-type normal")
    p.next_matching(r"window: content-type 0 0$", "C8 のふつうの欄への切り替え")
    time.sleep(0.3)
    bench.tap(KEY_A)
    p.next_matching(r"window: preedit あ$", "C8 のふつうの欄の「あ」")
    bench.tap(KEY_ENTER)
    p.next_matching(r"window: applied commit あ$", "C8 のふつうの欄の確定「あ」")
    results.append(("[c8] ふつうの欄に戻すと、元のモード(ひらがな)で変換して確定する", True))
    # もう一度パスワードの欄にすると、また直接入力になる。
    say(p, f"content-type {PASSWORD}")
    p.next_matching(r"window: content-type 192 8$", "C8 のパスワードの欄への切り替え")
    time.sleep(0.3)
    bench.tap(KEY_I)
    lines = p.until(r"window: key 23 released$", "C8 の 2 度目のパスワードの欄の i")
    again = "window: key 23 pressed" in lines and not any(line.startswith("window: preedit") for line in lines)
    results.append(("[c8] もう一度パスワードの欄にすると、また直接入力になる", again))
    results.append(bench.log_check(["kieli.log"]))


def c8_late(bench, results):
    """7 の 2-6(C8 の逆の順):アプリが先にパスワードの欄を有効にし、後から kieli-wayland をつないでも、
    パスワードの欄として扱われる。IME がつながると、アプリは enter を受けて欄を有効にし直し、
    入力の種類は activate と done の間に IME へ届く。
    """
    bench.compositors()
    p = bench.window("P", "--text-input", "--content-type", PASSWORD)
    time.sleep(0.5)
    bench.start_kieli()
    bench.wait_ready()
    p.next_matching(r"window: text-input enter", "後からつないだ IME での P の text-input enter")
    time.sleep(0.3)
    bench.tap(KEY_ZENKAKU_HANKAKU)
    bench.tap(KEY_A, KEY_K)
    lines = p.until(r"window: key 37 released$", "C8 の逆の順のパスワードの欄の a と k")
    direct = ["window: key 30 pressed", "window: key 30 released", "window: key 37 pressed"]
    keys = [line for line in lines if line.startswith("window: key ")]
    no_preedit = not any(line.startswith("window: preedit") for line in lines)
    results.append((f"[c8-late] アプリが先でも、パスワードの欄では、ひらがなのモードでキーがそのまま届く(届いたキー: {keys})",
                    keys[:3] == direct and no_preedit))
    say(p, "content-type normal")
    p.next_matching(r"window: content-type 0 0$", "C8 の逆の順のふつうの欄への切り替え")
    time.sleep(0.3)
    bench.tap(KEY_A)
    p.next_matching(r"window: preedit あ$", "C8 の逆の順のふつうの欄の「あ」")
    bench.tap(KEY_ENTER)
    p.next_matching(r"window: applied commit あ$", "C8 の逆の順のふつうの欄の確定「あ」")
    results.append(("[c8-late] ふつうの欄に戻すと、ひらがなで変換して確定する", True))
    results.append(bench.log_check(["kieli.log"]))


def measure(bench, lines, press, pattern, after, count):
    """キーを送ってから、pattern に合う行をアプリから読むまでの時間(ミリ秒)を count 回測る。after は 1 回ごとの後片付け。"""
    samples = []
    for _ in range(count):
        start = len(lines.stamps)
        sent = time.monotonic()
        press()
        lines.until(pattern, f"測定の {pattern}")
        got = next(t for t, line in lines.stamps[start:] if re.match(pattern, line))
        samples.append((got - sent) * 1000)
        after()
        time.sleep(0.05)
    return samples


def summary(samples):
    ordered = sorted(samples)
    pick = lambda q: ordered[min(len(ordered) - 1, int(q * len(ordered)))]
    return (f"{len(ordered)} 回、中央値 {pick(0.5):.2f} ms、90 % 点 {pick(0.9):.2f} ms、"
            f"最小 {ordered[0]:.2f} ms、最大 {ordered[-1]:.2f} ms")


def latency(bench, results):
    """7 の 2-6(C10):キーを送ってから、アプリに届くまでの時間。基準の値は運用者が決めるので、判定はしない。

    測る時間は、この道具が親の seinas-standalone の標準入力へキーの行を書いた時刻から、テスト用のアプリが
    標準出力に書いた行を、この道具が読んだ時刻まで。親と入れ子の 2 つのコンポジタと、パイプの読み書きを含む。
    kieli-wayland の分(Seinas → Kieli → Seinas の 1 往復)は、同じ道具で測った「Kieli が無いとき」との差で見る。
    """
    count = 50
    bench.compositors()
    # IME がつながっていない間は、Seinas は text-input の enter を送らない(つないだ後に届く)。
    a = bench.window("A", "--text-input")
    time.sleep(0.3)

    def tap_x():
        bench.tap(KEY_X)

    def released_x():
        a.next_matching(r"window: key 45 released$", "X の解放")

    # 1. kieli-wayland が無いとき:キーは Seinas からアプリへ直接届く。
    without = measure(bench, a, tap_x, r"window: key 45 pressed$", released_x, count)
    # 2. kieli-wayland があり、直接入力のモード:キーは Kieli を通り、virtual-keyboard で戻る。
    bench.start_kieli()
    bench.wait_ready()
    a.next_matching(r"window: text-input enter", "kieli-wayland をつないだ後の text-input enter")
    time.sleep(0.3)
    through = measure(bench, a, tap_x, r"window: key 45 pressed$", released_x, count)
    # 3. ひらがなのモード:a を押してから、未確定文字「あ」がアプリに届くまで。Esc で取り消してから次を測る。
    bench.tap(KEY_ZENKAKU_HANKAKU)
    time.sleep(0.3)

    def tap_a():
        bench.tap(KEY_A)

    def cancel():
        bench.tap(KEY_ESC)
        a.next_matching(r"window: preedit ?$", "Esc の後の空の未確定文字")

    preedit = measure(bench, a, tap_a, r"window: preedit あ$", cancel, count)
    for name, samples in (("Kieli が無いときの、キーの押下", without),
                          ("Kieli の直接入力のモードの、キーの押下(virtual-keyboard で戻る)", through),
                          ("Kieli のひらがなのモードの、未確定文字「あ」", preedit)):
        print(f"  [latency] {name}: {summary(samples)}")
        print(f"    全部(ms): {' '.join(f'{v:.2f}' for v in samples)}")
        results.append((f"[latency] {name}: {summary(samples)}", True))
    results.append(bench.log_check(["kieli.log"]))


def shot(bench, name):
    """fake screen の dump(PPM)を、作業用の場所の shots/ に PNG で残す。"""
    data = (bench.work / "screen.ppm").read_bytes()
    match = re.match(rb"P6\s+(\d+)\s+(\d+)\s+\d+\s", data)
    width, height = int(match.group(1)), int(match.group(2))
    pixels = data[match.end():]
    raw = b"".join(b"\0" + pixels[y * width * 3:(y + 1) * width * 3] for y in range(height))

    def chunk(kind, body):
        return struct.pack(">I", len(body)) + kind + body + struct.pack(">I", zlib.crc32(kind + body))

    png = (b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", width, height, 8, 2, 0, 0, 0))
           + chunk(b"IDAT", zlib.compress(raw)) + chunk(b"IEND", b""))
    (bench.work / "shots").mkdir(exist_ok=True)
    (bench.work / "shots" / f"{name}.png").write_bytes(png)


def app_env(bench):
    """本物のアプリの環境。フォントの置き場(利用者のフォントを含む)は、ふだんのまま使う。"""
    env = dict(bench.env, WAYLAND_DISPLAY=str(bench.work / "seinas-0"), GDK_BACKEND="wayland",
               GSK_RENDERER="cairo", WAYLAND_DEBUG="1", HOME=str(Path.home()), LANG="C.UTF-8")
    env.pop("XDG_DATA_HOME")
    env.pop("XDG_CONFIG_HOME")
    return env


def protocol_order(log, first, second):
    """アプリの WAYLAND_DEBUG の記録で、first に合う行の後に second に合う行があるか(最後の組で見る)。"""
    lines = log.read_text(errors="replace").splitlines()
    firsts = [i for i, line in enumerate(lines) if re.search(first, line)]
    seconds = [i for i, line in enumerate(lines) if re.search(second, line)]
    return bool(firsts) and bool(seconds) and firsts[-1] < seconds[-1], lines


def type_direct_abc_def(bench):
    for code in (KEY_A, KEY_B, KEY_C, KEY_SPACE, KEY_D, KEY_E, KEY_F):
        bench.tap(code)
        time.sleep(0.05)


def gtk(bench, results):
    bench.compositors(size="1024x768", dump=True)
    bench.start_kieli()
    bench.wait_ready()
    app_log = bench.work / "gtk4-demo.log"
    app = bench.start("gtk4-demo --run=entry_undo", ["gtk4-demo", "--run=entry_undo"], app_env(bench),
                      stderr=open(app_log, "wb"))
    wait_until(lambda: b"zwp_text_input_v3" in app_log.read_bytes() and b".enter(" in app_log.read_bytes(),
               "gtk4-demo の text-input enter")
    time.sleep(1.0)

    # C1:入力欄に abc def を直接入力のモードで入れ、半角/全角でひらがなにして「か」を確定する。
    type_direct_abc_def(bench)
    bench.tap(KEY_ZENKAKU_HANKAKU)
    bench.tap(KEY_K, KEY_A)
    time.sleep(0.8)
    shot(bench, "gtk-1-preedit-ka")
    bench.tap(KEY_ENTER)
    time.sleep(0.8)
    shot(bench, "gtk-2-committed-ka")
    log = app_log.read_text(errors="replace")
    c1 = 'preedit_string("か", 3, 3)' in log and 'commit_string("か")' in log
    results.append(("[gtk] C1 未確定文字「か」が届き、Enter で「か」が確定する(画面:gtk-1・gtk-2)", c1))

    # C2:k y → Backspace → Esc。
    bench.tap(KEY_K, KEY_Y, KEY_BACKSPACE)
    time.sleep(0.5)
    bench.tap(KEY_ESC)
    time.sleep(0.5)
    preedits = re.findall(r'preedit_string\("([^"]*)"', app_log.read_text(errors="replace"))
    c2 = preedits[-4:] == ["ｋ", "ｋｙ", "ｋ", ""]
    results.append((f"[gtk] C2 Backspace で「ｋｙ」が「ｋ」に戻り、Esc で空になる(届いた未確定文字: {preedits[-4:]})", c2))

    # C6 の 1:欄を abc def にし直して、「か」の後に Ctrl+A。正しい順なら、か を含む全体が選ばれる。
    bench.key(KEY_LEFT_CTRL, True)
    bench.tap(KEY_A)
    bench.key(KEY_LEFT_CTRL, False)
    bench.tap(KEY_DELETE)
    bench.tap(KEY_ZENKAKU_HANKAKU)
    type_direct_abc_def(bench)
    bench.tap(KEY_ZENKAKU_HANKAKU)
    bench.tap(KEY_K, KEY_A)
    time.sleep(0.5)
    bench.key(KEY_LEFT_CTRL, True)
    bench.tap(KEY_A)
    bench.key(KEY_LEFT_CTRL, False)
    time.sleep(0.8)
    shot(bench, "gtk-3-ctrl-a")
    ordered, _ = protocol_order(app_log, r'commit_string\("か"\)', r"wl_keyboard@\d+\.key\(\d+, \d+, 30, 1\)")
    results.append(("[gtk] C6 Ctrl+A:アプリに commit_string(か) が key(30) より先に届く(画面:gtk-3。か を含む全体が選ばれる)",
                    ordered))

    # C6 の 2:欄を abc def にし直して、「か」の後に Ctrl+Left。正しい順なら、欄は abc defか のまま。
    bench.tap(KEY_DELETE)
    bench.tap(KEY_ZENKAKU_HANKAKU)
    type_direct_abc_def(bench)
    bench.tap(KEY_ZENKAKU_HANKAKU)
    bench.tap(KEY_K, KEY_A)
    time.sleep(0.5)
    bench.key(KEY_LEFT_CTRL, True)
    bench.tap(KEY_LEFT)
    bench.key(KEY_LEFT_CTRL, False)
    time.sleep(0.8)
    shot(bench, "gtk-4-ctrl-left")
    ordered, _ = protocol_order(app_log, r'commit_string\("か"\)', r"wl_keyboard@\d+\.key\(\d+, \d+, 105, 1\)")
    results.append(("[gtk] C6 Ctrl+Left:アプリに commit_string(か) が key(105) より先に届く(画面:gtk-4。欄は abc defか)",
                    ordered))
    print(f"gtk4-demo: {'動いている' if app.poll() is None else '終わった'}")


def foot(bench, results):
    bench.compositors(size="1024x768", dump=True)
    bench.start_kieli()
    bench.wait_ready()
    out = bench.work / "foot-input.bin"
    app_log = bench.work / "foot.log"
    bench.start("foot", ["foot", "sh", "-c", f"stty raw -echo; exec cat > {out}"], app_env(bench),
                stderr=open(app_log, "wb"))
    wait_until(lambda: out.exists() and b".enter(" in app_log.read_bytes(), "foot の起動")
    time.sleep(1.0)
    type_direct_abc_def(bench)
    bench.tap(KEY_ZENKAKU_HANKAKU)
    bench.tap(KEY_K, KEY_A)
    time.sleep(0.8)
    shot(bench, "foot-1-preedit-ka")
    bench.tap(KEY_ENTER)
    # C6:「か」の後に Ctrl+A、「か」の後に Ctrl+Left。
    bench.tap(KEY_K, KEY_A)
    time.sleep(0.3)
    bench.key(KEY_LEFT_CTRL, True)
    bench.tap(KEY_A)
    bench.key(KEY_LEFT_CTRL, False)
    bench.tap(KEY_K, KEY_A)
    time.sleep(0.3)
    bench.key(KEY_LEFT_CTRL, True)
    bench.tap(KEY_LEFT)
    bench.key(KEY_LEFT_CTRL, False)
    time.sleep(1.0)
    shot(bench, "foot-2-after")
    data = out.read_bytes()
    print(f"foot へ届いたバイト列: {data!r}")
    ka = "か".encode()
    c1 = data.startswith(b"abc def" + ka)
    results.append(("[foot] C1 直接入力の abc def の後に、確定した「か」が端末へ届く", c1))
    rest = data[len(b"abc def" + ka):]
    results.append(("[foot] C6 Ctrl+A:「か」が 0x01(Ctrl+A)より先に端末へ届く", rest.startswith(ka + b"\x01")))
    rest = rest[len(ka) + 1:]
    results.append((f"[foot] C6 Ctrl+Left:「か」が Ctrl+Left のエスケープ列より先に端末へ届く(残り: {rest!r})",
                    rest.startswith(ka + b"\x1b")))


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
    parser.add_argument("--scenario", choices=["passthrough", "text-input", "repeat", "failures", "c8", "c8-late", "latency",
                                                   "gtk", "foot", "all"],
                        default="all")
    args = parser.parse_args()
    seinas_dir = args.seinas.resolve()
    kieli = args.kieli.resolve()
    print(f"kieli: {git_head(ROOT)}(作業ツリーの変更は {'あり' if dirty(ROOT) else 'なし'})、kieli-wayland: {kieli}")
    print(f"seinas: {git_head(seinas_dir)}({seinas_dir})")

    scenarios = {"passthrough": passthrough, "text-input": text_input, "repeat": repeat, "failures": failures,
                 "c8": c8, "c8-late": c8_late, "latency": latency, "gtk": gtk, "foot": foot}
    # all は、本物のアプリの場面を含まない(アプリを入れていない手元でも回せるように)。
    names = (["passthrough", "text-input", "repeat", "failures", "c8", "c8-late"] if args.scenario == "all"
             else [args.scenario])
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
