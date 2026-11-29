//! keymap の受け渡しに使う共有メモリー。
//!
//! virtual-keyboard へ渡す keymap は、Kieli が自分で作った memfd に書く。memfd へは `write()` を使わず、
//! `ftruncate` で要る長さを取ってから `mmap` で書く(ZeikOS では memfd への `write()` が EBADF になるため。
//! `docs/stage2-design.md` の 2.4・8.1)。grab で届いた fd は読むだけで、送り返さない。

use std::fs::File;
use std::io;
use std::os::fd::{AsFd, OwnedFd};
use std::os::unix::fs::FileExt;
use std::ptr;

use rustix::fs::{MemfdFlags, SealFlags};
use rustix::mm::{MapFlags, ProtFlags};

/// grab で届いた keymap の fd から、`size` バイトを読む。
///
/// まず読むだけの `mmap`(MAP_PRIVATE)で読み、できなければ `pread` で読む。
pub fn read_keymap(fd: OwnedFd, size: usize) -> io::Result<Vec<u8>> {
    if size == 0 {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "empty keymap"));
    }
    match read_with_mmap(&fd, size) {
        Ok(bytes) => Ok(bytes),
        Err(_) => {
            let mut bytes = vec![0; size];
            File::from(fd).read_exact_at(&mut bytes, 0)?;
            Ok(bytes)
        }
    }
}

fn read_with_mmap(fd: &OwnedFd, size: usize) -> io::Result<Vec<u8>> {
    // SAFETY: 新しいマッピングを作り、読み終えたらすぐ外す。ほかの所はこのマッピングを指さない。
    unsafe {
        let map = rustix::mm::mmap(
            ptr::null_mut(),
            size,
            ProtFlags::READ,
            MapFlags::PRIVATE,
            fd.as_fd(),
            0,
        )?;
        let bytes = std::slice::from_raw_parts(map.cast::<u8>(), size).to_vec();
        rustix::mm::munmap(map, size)?;
        Ok(bytes)
    }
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
    fn an_empty_keymap_is_refused() {
        assert!(keymap_memfd(&[]).is_err());
    }
}
