//! Code de sortie apres arret demande par signal (#282).

#[test]
fn sigint_rend_130() {
    assert_eq!(
        checkmate_platform::watcher_engine::stop_exit_code(true),
        130
    );
}

#[test]
fn sigterm_rend_0() {
    assert_eq!(checkmate_platform::watcher_engine::stop_exit_code(false), 0);
}
