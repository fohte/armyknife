use std::path::Path;

pub(super) fn is_session_store_change(event: &notify::Event) -> bool {
    if event.need_rescan() {
        return true;
    }

    let is_database_file = |path: &Path| {
        path.file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name == "sessions.db" || name == "sessions.db-wal")
    };

    match event.kind {
        notify::EventKind::Modify(
            notify::event::ModifyKind::Data(_) | notify::event::ModifyKind::Any,
        ) => event.paths.iter().any(|path| is_database_file(path)),
        notify::EventKind::Create(
            notify::event::CreateKind::File | notify::event::CreateKind::Any,
        )
        | notify::EventKind::Remove(
            notify::event::RemoveKind::File | notify::event::RemoveKind::Any,
        ) => event.paths.iter().any(|path| is_database_file(path)),
        _ => false,
    }
}

pub(super) fn forward_session_store_event(
    event: notify::Result<notify::Event>,
    signal_refresh: impl FnOnce(),
) {
    match event {
        Ok(event) if is_session_store_change(&event) => signal_refresh(),
        Ok(_) => {}
        Err(error) => {
            tracing::warn!(%error, "session store filesystem watcher reported an error");
            signal_refresh();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use notify::event::Flag;
    use rstest::rstest;
    use std::path::PathBuf;

    #[rstest]
    #[case::database_data_change(Ok(notify::Event {
        kind: notify::EventKind::Modify(notify::event::ModifyKind::Data(
            notify::event::DataChange::Any,
        )),
        paths: vec![PathBuf::from("/fixture-store/sessions.db")],
        attrs: Default::default(),
    }), true)]
    #[case::watcher_error(Err(notify::Error::generic("fixture watcher error")), true)]
    #[case::unrelated_event(Ok(notify::Event {
        kind: notify::EventKind::Modify(notify::event::ModifyKind::Data(
            notify::event::DataChange::Any,
        )),
        paths: vec![PathBuf::from("/fixture-store/notes.txt")],
        attrs: Default::default(),
    }), false)]
    fn signals_refresh_for_store_changes_and_watcher_errors(
        #[case] event: notify::Result<notify::Event>,
        #[case] expected: bool,
    ) {
        let mut signaled = false;

        forward_session_store_event(event, || signaled = true);

        assert_eq!(signaled, expected);
    }

    #[rstest]
    #[case::database_data(
        "/sessions/sessions.db",
        notify::EventKind::Modify(notify::event::ModifyKind::Data(
            notify::event::DataChange::Any
        )),
        true
    )]
    #[case::wal_data(
        "/sessions/sessions.db-wal",
        notify::EventKind::Modify(notify::event::ModifyKind::Data(
            notify::event::DataChange::Any
        )),
        true
    )]
    #[case::generic_database_modify(
        "/sessions/sessions.db",
        notify::EventKind::Modify(notify::event::ModifyKind::Any),
        true
    )]
    #[case::database_create(
        "/sessions/sessions.db",
        notify::EventKind::Create(notify::event::CreateKind::File),
        true
    )]
    #[case::generic_database_create(
        "/sessions/sessions.db",
        notify::EventKind::Create(notify::event::CreateKind::Any),
        true
    )]
    #[case::wal_create(
        "/sessions/sessions.db-wal",
        notify::EventKind::Create(notify::event::CreateKind::File),
        true
    )]
    #[case::wal_remove(
        "/sessions/sessions.db-wal",
        notify::EventKind::Remove(notify::event::RemoveKind::File),
        true
    )]
    #[case::database_remove(
        "/sessions/sessions.db",
        notify::EventKind::Remove(notify::event::RemoveKind::File),
        true
    )]
    #[case::shared_memory_ignored(
        "/sessions/sessions.db-shm",
        notify::EventKind::Modify(notify::event::ModifyKind::Data(
            notify::event::DataChange::Any
        )),
        false
    )]
    #[case::legacy_json_ignored(
        "/sessions/old-session.json",
        notify::EventKind::Modify(notify::event::ModifyKind::Data(
            notify::event::DataChange::Any
        )),
        false
    )]
    #[case::unrelated_file_ignored(
        "/sessions/notes.txt",
        notify::EventKind::Modify(notify::event::ModifyKind::Data(
            notify::event::DataChange::Any
        )),
        false
    )]
    fn filters_session_store_events(
        #[case] path: &str,
        #[case] kind: notify::EventKind,
        #[case] expected: bool,
    ) {
        let event = notify::Event {
            kind,
            paths: vec![PathBuf::from(path)],
            attrs: Default::default(),
        };

        assert_eq!(is_session_store_change(&event), expected);
    }

    #[test]
    fn accepts_database_paths_in_batch_events() {
        let event = notify::Event {
            kind: notify::EventKind::Modify(notify::event::ModifyKind::Any),
            paths: vec![
                PathBuf::from("/sessions/old-session.json"),
                PathBuf::from("/sessions/sessions.db-wal"),
            ],
            attrs: Default::default(),
        };

        let expected = true;
        assert_eq!(is_session_store_change(&event), expected);
    }

    #[test]
    fn accepts_rescan_events_without_database_paths() {
        let event = notify::Event::new(notify::EventKind::Other).set_flag(Flag::Rescan);
        let expected = true;

        assert_eq!(is_session_store_change(&event), expected);
    }
}
