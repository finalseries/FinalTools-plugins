use std::path::PathBuf;

pub(crate) fn create(prefix: &str) -> PathBuf {
    use std::sync::atomic::{AtomicU64, Ordering};
    // Windows can keep a deleted name unavailable while another process holds a handle.
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let pid = std::process::id();
    std::iter::from_fn(|| Some(NEXT.fetch_add(1, Ordering::Relaxed)))
        .map(|n| std::env::temp_dir().join(format!("preview-{prefix}-{pid}-{n}")))
        .find(|folder| match std::fs::create_dir(folder) {
            Ok(()) => true,
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => false,
            Err(e) => panic!("{}: {e}", folder.display()),
        })
        .unwrap()
}
