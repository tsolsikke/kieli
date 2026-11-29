//! 偽のコンポジタにつないで、kieli-wayland の振る舞いを確かめる(第 2 段階の 2-1・2-2)。

mod fake;

use std::time::Duration;

use fake::{Config, Fake, Order, Seen, assert_only_known_messages, keymap_bytes, wait_exit};

/// 起動して、input method・grab・virtual-keyboard と、virtual-keyboard の keymap が届くまで進める。
fn ready(fake: &Fake, keymap: &[u8]) {
    assert_eq!(fake.next(), Seen::InputMethod);
    assert_eq!(fake.next(), Seen::Grab);
    assert_eq!(fake.next(), Seen::VirtualKeyboard);
    assert_eq!(fake.next(), Seen::VirtualKeymap(keymap.to_vec()));
}

#[test]
fn keys_come_back_unchanged_through_the_virtual_keyboard() {
    let config = Config::ime_socket();
    let keymap = config.keymap.clone();
    let fake = Fake::start("keys", config);
    let kieli = fake.spawn_kieli(&[]);
    // grab で届いた keymap と同じバイト列(終わりの NUL を含む)が、virtual-keyboard に渡る。
    ready(&fake, &keymap);

    fake.order(Order::Modifiers(1, 0, 0, 0));
    assert_eq!(fake.next(), Seen::VirtualModifiers(1, 0, 0, 0));
    fake.order(Order::Key(30, true));
    assert_eq!(fake.next(), Seen::VirtualKey(30, 1));
    fake.order(Order::Key(30, false));
    assert_eq!(fake.next(), Seen::VirtualKey(30, 0));
    fake.order(Order::Modifiers(0, 0, 0, 0));
    assert_eq!(fake.next(), Seen::VirtualModifiers(0, 0, 0, 0));

    // 押したことを渡していないキーの「離した」は、渡さない。
    fake.order(Order::Key(31, false));
    fake.order(Order::Key(32, true));
    assert_eq!(fake.next(), Seen::VirtualKey(32, 1));

    // 緊急解除と同じく、エラーを送らずに接続を切ると、つなぎ直さずに終わる。
    fake.order(Order::Disconnect);
    let (code, stderr) = wait_exit(kieli);
    assert_eq!(code, Some(13), "{stderr}");
    assert!(
        stderr.contains("the connection to the compositor was closed"),
        "{stderr}"
    );
    assert!(stderr.contains("the input method is ready"), "{stderr}");
    // C14:ログは決まった文だけで、キーの番号などは出ない。
    assert_only_known_messages(&stderr);
    fake.nothing_for(Duration::from_millis(100));
}

#[test]
fn a_second_input_method_ends_with_unavailable() {
    let config = Config {
        refuse: true,
        ..Config::ime_socket()
    };
    let fake = Fake::start("unavailable", config);
    let (code, stderr) = wait_exit(fake.spawn_kieli(&[]));
    assert_eq!(code, Some(12), "{stderr}");
    assert!(stderr.contains("unavailable"), "{stderr}");
    assert_only_known_messages(&stderr);
    assert_eq!(fake.next(), Seen::InputMethod);
    assert_eq!(fake.next(), Seen::Grab);
    // 受け入れられなかったので、virtual-keyboard は作らない。
    fake.nothing_for(Duration::from_millis(100));
}

#[test]
fn a_socket_without_the_input_method_global_ends_the_ime() {
    let config = Config {
        input_method: false,
        ..Config::ime_socket()
    };
    let fake = Fake::start("no-global", config);
    let (code, stderr) = wait_exit(fake.spawn_kieli(&[]));
    assert_eq!(code, Some(11), "{stderr}");
    assert!(stderr.contains("zwp_input_method_manager_v2"), "{stderr}");
    assert_only_known_messages(&stderr);
    fake.nothing_for(Duration::from_millis(100));
}

#[test]
fn a_socket_without_the_virtual_keyboard_global_ends_the_ime() {
    let config = Config {
        virtual_keyboard: false,
        ..Config::ime_socket()
    };
    let fake = Fake::start("no-virtual-keyboard", config);
    let (code, stderr) = wait_exit(fake.spawn_kieli(&[]));
    assert_eq!(code, Some(11), "{stderr}");
    assert!(
        stderr.contains("zwp_virtual_keyboard_manager_v1"),
        "{stderr}"
    );
}

#[test]
fn no_compositor_ends_the_ime() {
    let fake = Fake::start("no-compositor", Config::ime_socket());
    let child = std::process::Command::new(env!("CARGO_BIN_EXE_kieli-wayland"))
        .env("WAYLAND_DISPLAY", fake.dir.join("no-such-socket"))
        .env("XDG_RUNTIME_DIR", &fake.dir)
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let (code, stderr) = wait_exit(fake::Kieli::new(child));
    assert_eq!(code, Some(10), "{stderr}");
    assert_only_known_messages(&stderr);
}

#[test]
fn a_new_keymap_reaches_the_virtual_keyboard() {
    // C11 の偽の部分:grab の keymap が替わったら、virtual-keyboard にも新しい keymap を渡す。
    let config = Config::ime_socket();
    let jp = config.keymap.clone();
    let fake = Fake::start("keymap-change", config);
    let kieli = fake.spawn_kieli(&[]);
    ready(&fake, &jp);

    let us = keymap_bytes("pc105", "us");
    fake.order(Order::Keymap(us.clone()));
    assert_eq!(fake.next(), Seen::VirtualKeymap(us));
    // 替わった後も、キーはそのまま戻る。
    fake.order(Order::Key(26, true));
    assert_eq!(fake.next(), Seen::VirtualKey(26, 1));

    fake.order(Order::Disconnect);
    let (code, stderr) = wait_exit(kieli);
    assert_eq!(code, Some(13), "{stderr}");
    // us の keymap には切り替えのキーの既定が無いので、そう明示する。
    assert!(
        stderr.contains("no key in the keymap switches the input mode"),
        "{stderr}"
    );
    assert_only_known_messages(&stderr);
}

#[test]
fn a_broken_keymap_ends_the_ime() {
    let config = Config {
        keymap: b"xkb_keymap {\0".to_vec(),
        ..Config::ime_socket()
    };
    let fake = Fake::start("broken-keymap", config);
    let (code, stderr) = wait_exit(fake.spawn_kieli(&[]));
    assert_eq!(code, Some(14), "{stderr}");
    assert!(
        stderr.contains("xkbcommon cannot compile the keymap"),
        "{stderr}"
    );
    assert_only_known_messages(&stderr);
}

#[test]
fn the_us_example_gives_a_switch_key() {
    let config = Config {
        keymap: keymap_bytes("pc105", "us"),
        ..Config::ime_socket()
    };
    let keymap = config.keymap.clone();
    let fake = Fake::start("us-example", config);
    let example = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../examples/kieli-wayland/switch-keys-us.conf"
    );
    let kieli = fake.spawn_kieli(&["--switch-keys", example]);
    ready(&fake, &keymap);
    fake.order(Order::Disconnect);
    let (code, stderr) = wait_exit(kieli);
    assert_eq!(code, Some(13), "{stderr}");
    assert!(
        !stderr.contains("no key in the keymap switches"),
        "{stderr}"
    );
}

/// 本物のシグナルを送り、決めた行と終わりの値(0)で終わることを確かめる。
fn stop_with(name: &str, signal: libc::c_int, line: &str) {
    let config = Config::ime_socket();
    let keymap = config.keymap.clone();
    let fake = Fake::start(name, config);
    let kieli = fake.spawn_kieli(&[]);
    ready(&fake, &keymap);
    // SAFETY: 自分が起こした子のプロセスの pid へ、シグナルを送るだけ。
    assert_eq!(unsafe { libc::kill(kieli.pid() as libc::pid_t, signal) }, 0);
    let (code, stderr) = wait_exit(kieli);
    assert_eq!(code, Some(0), "{stderr}");
    assert!(stderr.contains(line), "{stderr}");
    assert_only_known_messages(&stderr);
}

#[test]
fn sigterm_ends_the_ime_cleanly() {
    stop_with("sigterm", libc::SIGTERM, "stopped by SIGTERM");
}

#[test]
fn sigint_ends_the_ime_cleanly() {
    stop_with("sigint", libc::SIGINT, "stopped by SIGINT");
}
