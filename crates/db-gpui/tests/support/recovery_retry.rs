// Real SQLite locking in the native fixture's private state directory.
async fn storage_retry_case(h: &NativeHarness, cx: &mut AsyncApp) -> Result<(), String> {
    let path = Store::default_path().map_err(|e| e.to_string())?;
    let blocker = rusqlite::Connection::open(&path).map_err(|e| e.to_string())?;
    blocker.execute_batch("BEGIN IMMEDIATE").map_err(|e| e.to_string())?;
    let draft_id = h.update(cx, |view, window, cx| {
        let tab = view.active_tab().unwrap();
        let mut input = ElementInputHandler::new(window.bounds(), tab.editor.clone());
        input.replace_text_in_range(None, " -- transient storage fixture", window, cx);
        tab.draft_id.clone()
    })?;
    h.wait(cx, "locked draft write", |view, _| view.active_tab().is_some_and(|tab| tab.recovery_failed))
        .await?;
    blocker.execute_batch("ROLLBACK").map_err(|e| e.to_string())?;
    h.wait(cx, "unchanged draft retried", |view, _| view.active_tab().is_some_and(|tab|
        !tab.recovery_failed && tab.persisted_revision > 0 && tab.persisted_revision == tab.recovery_revision
    )).await?;
    let saved = Store::open(&path).and_then(|store| store.drafts()).map_err(|e| e.to_string())?;
    require(saved.iter().any(|draft| draft.tab_id == draft_id && draft.sql.contains("transient storage fixture")),
        "The failed write was not retried on disk without another edit")?;
    blocker.execute_batch("BEGIN IMMEDIATE").map_err(|e| e.to_string())?;
    h.update(cx, |view, window, cx| {
        let id = view.active_tab().unwrap().id;
        view.close_tab_after_edits(id, window, cx);
    })?;
    h.wait(cx, "locked discard", |view, _| view.recovery_retry_at.is_some() && !view.draft_deletions.is_empty())
        .await?;
    blocker.execute_batch("ROLLBACK").map_err(|e| e.to_string())?;
    h.wait(cx, "discard cleanup retried", |view, _| !view.recovery_busy && view.draft_deletions.is_empty()
        && view.recovery_retry_at.is_none()).await?;
    let drafts = Store::open(path).and_then(|store| store.drafts()).map_err(|e| e.to_string())?;
    require(drafts.iter().all(|draft| draft.tab_id != draft_id), "Discarded SQL returned after the store unlocked")?;
    println!("PASS recovery checkpoint and discard retry after real SQLite writer locks");
    Ok(())
}
