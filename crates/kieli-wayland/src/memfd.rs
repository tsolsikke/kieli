//! keymap の受け渡しに使う共有メモリー。
//!
//! virtual-keyboard へ渡す keymap は、Kieli が自分で作った memfd に書く。memfd へは `write()` を使わず、
//! `ftruncate` で要る長さを取ってから `mmap` で書く(ZeikOS では memfd への `write()` が EBADF になるため。
//! `docs/stage2-design.md` の 2.4・8.1)。grab で届いた fd は `pread` で読むだけで(mmap しない。2.3)、送り返さない。

use std::fs::File;
use std::io;
use std::os::fd::OwnedFd;
use std::os::unix::fs::FileExt;
use std::ptr;

use rustix::fs::{MemfdFlags, SealFlags};
use rustix::mm::{MapFlags, ProtFlags};

/// grab で届く keymap の大きさの上限(バイト)。Seinas の jp106 の keymap は、およそ 64 KiB。
pub const MAX_KEYMAP_BYTES: usize = 1024 * 1024;

/// grab で届いた keymap の fd から、`size` バイトを読む。
///
/// mmap はせず、`pread`(`read_exact_at`)だけで読む。送り手が名乗る大きさがファイルより大きいときや、読む間に
/// ファイルを縮めたときに、mmap では SIGBUS で落ちるが、`pread` なら足りないという誤りで返る(`docs/stage2-design.md`
/// の 2.3)。大きさが 0 か、[`MAX_KEYMAP_BYTES`] を越えるときは、読む前に断る(バイト列を取る前に)。
/// ZeikOS では `pread64` が要る(今の ZeikOS では ENOSYS になる)。
pub fn read_keymap(fd: OwnedFd, size: usize) -> io::Result<Vec<u8>> {
    if size == 0 {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "empty keymap"));
    }
    if size > MAX_KEYMAP_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "keymap too large",
        ));
    }
    let mut bytes = vec![0; size];
    File::from(fd).read_exact_at(&mut bytes, 0)?;
    Ok(bytes)
}

/// `bytes` を書いた memfd を作る。書いた後は、大きさと中身を変えられないように封をする。
pub fn keymap_memfd(bytes: &[u8]) -> io::Result<OwnedFd> {
    if bytes.is_empty() {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "empty keymap"));
    }
    let fd = rustix::fs::memfd_create(
        "kieli-keymap",
        MemfdFlags::CLOEXEC | MemfdFlags::ALLOW_SEALING,
    )?;
    rustix::fs::ftruncate(&fd, bytes.len() as u64)?;
    // SAFETY: 作ったばかりの memfd を、長さぶんだけ書き込める形でマップし、写したらすぐ外す。
    unsafe {
        let map = rustix::mm::mmap(
            ptr::null_mut(),
            bytes.len(),
            ProtFlags::READ | ProtFlags::WRITE,
            MapFlags::SHARED,
            &fd,
            0,
        )?;
        ptr::copy_nonoverlapping(bytes.as_ptr(), map.cast::<u8>(), bytes.len());
        rustix::mm::munmap(map, bytes.len())?;
    }
    rustix::fs::fcntl_add_seals(
        &fd,
        SealFlags::SHRINK | SealFlags::GROW | SealFlags::WRITE | SealFlags::SEAL,
    )?;
    Ok(fd)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_keymap_round_trips_through_a_memfd() {
        let bytes = b"xkb_keymap { };\0".to_vec();
        let fd = keymap_memfd(&bytes).unwrap();
        assert_eq!(
            rustix::fs::fstat(&fd).unwrap().st_size as usize,
            bytes.len()
        );
        assert_eq!(read_keymap(fd, bytes.len()).unwrap(), bytes);
    }

    #[test]
    fn the_memfd_is_sealed() {
        let fd = keymap_memfd(b"abc\0").unwrap();
        let seals = rustix::fs::fcntl_get_seals(&fd).unwrap();
        assert!(seals.contains(SealFlags::WRITE | SealFlags::SHRINK | SealFlags::GROW));
        assert!(rustix::fs::ftruncate(&fd, 100).is_err());
    }

    #[test]
    fn a_keymap_shorter_than_its_size_is_an_error() {
        let bytes = b"xkb_keymap { };\0".to_vec();
        let fd = keymap_memfd(&bytes).unwrap();
        let error = read_keymap(fd, bytes.len() + 4096).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::UnexpectedEof);
    }

    #[test]
    fn a_keymap_over_the_limit_is_refused_before_reading() {
        let fd = keymap_memfd(b"abc\0").unwrap();
        let error = read_keymap(fd, MAX_KEYMAP_BYTES + 1).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidData);
        let fd = keymap_memfd(b"abc\0").unwrap();
        assert!(read_keymap(fd, 0).is_err());
    }

    #[test]
    fn an_empty_keymap_is_refused() {
        assert!(keymap_memfd(&[]).is_err());
    }
}
