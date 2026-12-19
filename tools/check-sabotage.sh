#!/bin/sh
# tools/check.sh の各検査が、壊したときに本当に落ちることを確かめる。
#
# 使い方:
#     tools/check-sabotage.sh
#
# 作業ツリーには触らない。追跡しているファイルを作業用のディレクトリへコピーし、そこで 1 つずつ壊して
# tools/check.sh を回す。壊し方ごとに、決めた検査が「落ちた」になり、ほかの検査が通ることを見る。
# 壊し方は、ネットワークを使わない(依存の壊し方は、作業用のディレクトリの中の path の crate を使う)。そのため、
# 始めに cargo fetch --locked で、依存の crate を(どの target のものも)手元へ取っておく。壊し方の中の
# cargo metadata --offline は、Windows 向けのものなど、ビルドでは取らない crate も要るため。
#
# 終わりの値:0 は全部の壊し方で期待どおりに落ちた、1 は期待と違うものがある。
set -eu
export LC_ALL=C.UTF-8

root=$(cd "$(dirname "$0")/.." && pwd)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
# ビルドの成果物は、壊し方の間で使い回す。
export CARGO_TARGET_DIR="$work/target"

(cd "$root" && cargo fetch --locked)

fresh() {
    rm -rf "$work/tree"
    mkdir "$work/tree"
    (cd "$root" && git ls-files -z --cached --others --exclude-standard | xargs -0 cp --parents -t "$work/tree")
}

lib=crates/kieli-core/src/lib.rs
status=0
# 壊し方を 1 つ試す。$1 は名前、$2 は落ちるはずの検査の名前(check.sh の出力の「-- 」の後の頭の部分)。
# $2 が空なら、全部の検査が通ることを期待する(壊さないときの確かめ)。
# 壊す手順は、関数 sabotage_<名前> に書く。
try() {
    name=$1
    expect=$2
    fresh
    (cd "$work/tree" && "sabotage_$name")
    out=$(cd "$work/tree" && tools/check.sh 2>&1) && code=0 || code=$?
    failed=$(echo "$out" | grep -E '^-- .*:落ちた$' | sed 's/^-- //; s/:落ちた$//')
    if [ -z "$expect" ]; then
        if [ $code -eq 0 ] && [ -z "$failed" ]; then
            echo "ok  $name:全部通った"
            return
        fi
    elif [ $code -ne 0 ] && [ "$(echo "$failed" | grep -c .)" -eq 1 ] && echo "$failed" | grep -q "^$expect"; then
        echo "ok  $name:「$expect」だけが落ちた"
    else
        echo "NG  $name:落ちた検査が期待と違う(期待は「${expect:-なし}」、終わりの値 $code)"
        echo "$out" | sed 's/^/    /'
        status=1
    fi
}

sabotage_none() { :; }
# テストのモジュールの前に、ファイルの中身を差し込む(後ろに足すと、clippy の items_after_test_module にも当たるため)。
insert_before_tests() {
    awk -v snippet="$1" '/^#\[cfg\(test\)\]$/ { printf "%s\n", snippet } { print }' "$lib" > "$lib.new"
    mv "$lib.new" "$lib"
}
sabotage_fmt() { insert_before_tests 'pub fn badly_formatted( ) {}
'; }
sabotage_clippy() { insert_before_tests '/// clippy の ptr_arg に当たる。
pub fn ptr_arg(s: &alloc::string::String) -> usize {
    s.len()
}
'; }
sabotage_test() { printf '\n#[test]\nfn fails() {\n    panic!("sabotage");\n}\n' >> crates/kieli-cli/src/main.rs; }
sabotage_rustdoc() { insert_before_tests '/// [`NoSuchItem`] への壊れたリンク。
pub fn broken_link() {}
'; }
sabotage_no_std() { sed -i 's|^#!\[no_std\]$|// no_std を外した。|' "$lib"; }
fake_dep() {
    mkdir -p "crates/$1/src"
    printf '#![no_std]\n' > "crates/$1/src/lib.rs"
    printf '[package]\nname = "%s"\nversion = "0.1.0"\nedition = "2024"\n' "$1" > "crates/$1/Cargo.toml"
    sed -i "s|^members = \[|members = [\n    \"crates/$1\",|" Cargo.toml
    printf '%s = { path = "../%s" }\n' "$1" "$1" >> crates/kieli-core/Cargo.toml
    cargo metadata --offline --format-version 1 > /dev/null
}
sabotage_dep_unlisted() { fake_dep some-helper; }
sabotage_dep_wayland() { fake_dep wayland-client; echo wayland-client >> tools/core-deps.allow; }
sabotage_target_missing() { :; }
# kieli-wayland の送りの詰まりと、押下と離しの配り先(第 2 段階の 2-3b)。どれも、直す前の形か、空回りする形に戻す。
app=crates/kieli-wayland/src/app.rs
wait=crates/kieli-wayland/src/wait.rs
# 送り待ちの量の上限が効かない。
sabotage_send_limit() {
    sed -i 's|if self.pending_bytes > self.options.max_pending_bytes {|if self.pending_bytes > self.options.max_pending_bytes.saturating_mul(1 << 20) {|' "$app"
    grep -q 'saturating_mul(1 << 20)' "$app"
}
# 送り残しがあっても POLLOUT を待たない(2-1 より前の形。詰まると、読み直されても送らずに止まる)。
sabotage_send_hang() {
    sed -i 's|(false, SendWait::PollOut) => (PollFlags::IN \| PollFlags::OUT, None),|(false, SendWait::PollOut) => (PollFlags::IN, None),|' "$wait"
    grep -q '(false, SendWait::PollOut) => (PollFlags::IN, None),' "$wait"
}
# POLLOUT を使わない動き方で、試し直しの間隔が短すぎる(空回り)。
sabotage_send_spin() {
    sed -i 's|Duration::from_millis(10);|Duration::from_micros(1);|' "$wait"
    grep -q 'Duration::from_micros(1);' "$wait"
}
# キーの繰り返しで、Event を作り直さず、押したときの Event のまま繰り返す(決定 9 の案 Y の前の形)。
sabotage_repeat_stale() {
    sed -i 's|self.keyboard.as_ref()?.translate(key, &self.switch_keys)$|self.repeater.pressed_event().filter(\|_\| key > 0)|' "$app"
    grep -q 'self.repeater.pressed_event().filter' "$app"
}
# キーの繰り返しの間隔の下限を外す(rate がとても大きいと、期限 0 の poll を続ける)。
sabotage_repeat_spin() {
    sed -i 's|as u64).max(MIN_INTERVAL)$|as u64)|' crates/kieli-wayland/src/repeat.rs
    ! grep -q 'max(MIN_INTERVAL)' crates/kieli-wayland/src/repeat.rs
}
# EINTR で poll をやり直すときに、残りの時間を数え直さない(シグナルが続くと、繰り返しの締切が来ない)。
sabotage_eintr_stale() {
    sed -i 's|remaining(until, poller.now());$|remaining(until, started);|' "$wait"
    grep -q 'remaining(until, started);' "$wait"
}
# grab で届いた keymap を、pread でなく mmap で読む形に戻す(名乗る大きさがファイルより大きいと、SIGBUS で落ちる)。
sabotage_keymap_mmap() {
    memfd=crates/kieli-wayland/src/memfd.rs
    # pread の前に、mmap で読む(使わない import を出さないため、pread の行は残す)。
    sed -i 's|^    File::from(fd).read_exact_at(&mut bytes, 0)?;$|    read_by_mmap(\&fd, \&mut bytes)?;\n&|' "$memfd"
    cat > "$work/snippet" <<'SNIPPET'
fn read_by_mmap(fd: &OwnedFd, bytes: &mut [u8]) -> io::Result<()> {
    // SAFETY: 壊し方。読むだけのマッピングを作り、写したらすぐ外す。
    unsafe {
        let map = rustix::mm::mmap(ptr::null_mut(), bytes.len(), ProtFlags::READ, MapFlags::PRIVATE, fd, 0)?;
        ptr::copy_nonoverlapping(map.cast::<u8>(), bytes.as_mut_ptr(), bytes.len());
        rustix::mm::munmap(map, bytes.len())?;
    }
    Ok(())
}
SNIPPET
    awk -v file="$work/snippet" '/^#\[cfg\(test\)\]$/ { while ((getline line < file) > 0) print line; print "" } { print }' "$memfd" > "$memfd.new"
    mv "$memfd.new" "$memfd"
    cargo fmt --all
    grep -q 'read_by_mmap(&fd, &mut bytes)?;' "$memfd"
}
# WAYLAND_DEBUG を外さない(wayland-backend が、未確定文字や確定した文字を含む通信を、標準エラーへ出す)。
sabotage_wayland_debug() {
    sed -i '/^    unsafe { std::env::remove_var("WAYLAND_DEBUG") };$/d' crates/kieli-wayland/src/main.rs
    ! grep -q 'remove_var("WAYLAND_DEBUG")' crates/kieli-wayland/src/main.rs
}
# 押したことを覚えていないキーの「離した」も、アプリへ渡す(配り先を見ない)。
sabotage_release_leak() {
    sed -i 's|self.pressed.remove(&key)$|self.pressed.remove(\&key).or(Some(Route::Application))|' crates/kieli-wayland/src/routes.rs
    grep -q 'or(Some(Route::Application))' crates/kieli-wayland/src/routes.rs
}

try none ""
try fmt "fmt"
try clippy "clippy"
try test "test"
try rustdoc "rustdoc"
try no_std "no_std"
try dep_unlisted "kieli-core の依存"
try dep_wayland "kieli-core の依存"
try send_limit "test"
try send_hang "test"
try send_spin "test"
try release_leak "test"
try repeat_stale "test"
try repeat_spin "test"
try eintr_stale "test"
try keymap_mmap "test"
try wayland_debug "test"
export KIELI_NO_STD_TARGET=no-such-target-none
try target_missing "no_std"
unset KIELI_NO_STD_TARGET
exit $status
