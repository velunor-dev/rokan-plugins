//! `read` refuses a gzip bomb with bounded memory. Alone in its test binary on purpose: the measurement is the
//! process's peak resident size, which other tests running in the same process would hide or inflate.

use rokan_plugin_core::package;
use std::io::Write;

/// The process's peak resident size in bytes.
fn peak_rss() -> u64 {
    let mut usage: libc::rusage = unsafe { std::mem::zeroed() };
    assert_eq!(
        unsafe { libc::getrusage(libc::RUSAGE_SELF, &mut usage) },
        0,
        "getrusage failed"
    );
    // Bytes on macOS, KiB on Linux.
    usage.ru_maxrss as u64 * if cfg!(target_os = "linux") { 1024 } else { 1 }
}

#[test]
fn read_refuses_a_gzip_bomb() {
    let mut e = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::best());
    let zeros = vec![0; 1 << 20];
    for _ in 0..1024 {
        e.write_all(&zeros).unwrap();
    }
    let bomb = e.finish().unwrap();
    drop(zeros);
    assert!(bomb.len() < package::MAX_ARCHIVE as usize, "{}", bomb.len());
    let before = peak_rss();
    let error = package::read(&bomb).unwrap_err();
    let grown = peak_rss() - before;
    assert!(grown < 64 << 20, "peak memory grew by {} MiB", grown >> 20);
    assert!(error.contains("unpacks to more than"), "{error}");
}
