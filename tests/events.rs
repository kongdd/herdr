use super::*;

#[test]
fn wake_coalesces() {
    let (tx, rx) = mpsc::sync_channel(1);
    for _ in 0..100 {
        notify(&tx)
    }
    assert_eq!(rx.try_iter().count(), 1);
}
