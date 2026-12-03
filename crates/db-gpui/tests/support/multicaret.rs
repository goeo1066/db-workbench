// Production editor, native text-input protocol and public action dispatch.
// Does not read or write the user's clipboard and does not claim physical OS IME coverage.
async fn multicaret_case(h: &NativeHarness, cx: &mut AsyncApp) -> Result<(), String> {
    use gpui_kit::component::input::{Backspace, Redo, Undo};
    input_protocol(h, cx).await?;
    let original = "SELECT x, x, x;";
    h.edit_sql(cx, original)?;
    h.update(cx, |view, _, cx| {
        view.active_tab()
            .unwrap()
            .editor
            .update(cx, |editor, cx| editor.set_selected_range(7..8, cx));
    })?;
    let chord = if cfg!(target_os = "macos") {
        "ctrl-g"
    } else {
        "alt-j"
    };
    h.key_chord(cx, chord).await?;
    h.key_chord(cx, chord).await?;
    h.update(cx, |view, window, cx| -> Result<(), String> {
        let editor = view.active_tab().unwrap().editor.clone();
        require(
            editor.read(cx).selection_count() == 3,
            "next-occurrence native key did not add three selections",
        )?;
        let mut handler = ElementInputHandler::new(window.bounds(), editor.clone());
        handler.replace_text_in_range(None, "한", window, cx);
        require(
            editor.read(cx).value().as_ref() == "SELECT 한, 한, 한;",
            "native broadcast insert",
        )?;
        handler.replace_text_in_range(None, "글", window, cx);
        require(
            editor.read(cx).value().as_ref() == "SELECT 한글, 한글, 한글;",
            "second native broadcast insert",
        )?;
        // Execute must be rejected before connection setup or any worker request.
        view.execute(cx);
        require(
            view.status.contains("one cursor"),
            "multi-selection execute was not rejected",
        )?;
        require(
            view.active_tab().unwrap().worker.is_none(),
            "multi-selection execution created a worker",
        )?;
        Ok(())
    })??;
    h.action(cx, Undo).await?;
    assert_editor(
        h,
        cx,
        "SELECT 한, 한, 한;",
        3,
        "one undo removes only latest user action",
    )?;
    h.action(cx, Undo).await?;
    assert_editor(h, cx, original, 3, "one undo restores all selections")?;
    h.action(cx, Redo).await?;
    assert_editor(h, cx, "SELECT 한, 한, 한;", 3, "redo restores all targets")?;
    h.key_chord(cx, "escape").await?;
    assert_editor(h, cx, "SELECT 한, 한, 한;", 1, "Escape leaves one caret")?;

    // Native marked text replaces differently sized Unicode selections once,
    // and cancellation restores selected source text, not just empty carets.
    let original = "🦀 xx 한글\r\nend";
    for commit_with_insert in [false, true] {
        h.edit_sql(cx, original)?;
        h.update(cx, |view, window, cx| -> Result<(), String> {
            let editor = view.active_tab().unwrap().editor.clone();
            editor.update(cx, |editor, cx| {
                editor.set_selected_range_with_direction(0..4, true, cx);
                editor.add_selection(5..7, cx);
                editor.add_selection(8..14, cx);
            });
            let mut handler = ElementInputHandler::new(window.bounds(), editor.clone());
            for preedit in ["ㅎ", "하", "한", "한글"] {
                handler.replace_and_mark_text_in_range(None, preedit, None, window, cx);
                require(
                    editor.read(cx).selection_count() == 3,
                    "IME lost suspended selections",
                )?;
                require(
                    editor.read(cx).value().starts_with("🦀 xx "),
                    "preedit modified secondary selections",
                )?;
            }
            if commit_with_insert {
                handler.replace_text_in_range(None, "한글", window, cx);
            } else {
                handler.unmark_text(window, cx);
            }
            require(
                !editor.read(cx).is_composing(),
                "composition did not finish",
            )?;
            Ok(())
        })??;
        assert_editor(
            h,
            cx,
            "한글 한글 한글\r\nend",
            3,
            "IME confirmed once at each target",
        )?;
        h.action(cx, Undo).await?;
        assert_editor(h, cx, original, 3, "IME undo original ranges")?;
        h.action(cx, Redo).await?;
        assert_editor(h, cx, "한글 한글 한글\r\nend", 3, "IME redo all ranges")?;
    }
    h.update(cx, |view, window, cx| -> Result<(), String> {
        let editor = view.active_tab().unwrap().editor.clone();
        editor.update(cx, |editor, cx| {
            // Isolate cancellation history from prior fixture document replacements.
            editor.set_value(original, window, cx);
            editor.set_selected_range(0..4, cx);
            editor.add_selection(5..7, cx);
        });
        let mut handler = ElementInputHandler::new(window.bounds(), editor);
        handler.replace_and_mark_text_in_range(None, "ㅎ", None, window, cx);
        handler.replace_and_mark_text_in_range(None, "", None, window, cx);
        Ok(())
    })??;
    assert_editor(h, cx, original, 2, "IME cancel restores replaced text")?;

    h.action(cx, Undo).await?;
    assert_editor(h, cx, original, 2, "cancel adds no destructive undo step")?;
    h.edit_sql(cx, "abcdef")?;
    h.update(cx, |view, window, cx| {
        let editor = view.active_tab().unwrap().editor.clone();
        editor.update(cx, |editor, cx| {
            editor.set_selected_range_with_direction(1..4, true, cx);
            editor.add_selection(2..5, cx);
            editor.add_selection(3..3, cx);
        });
        let mut handler = ElementInputHandler::new(window.bounds(), editor);
        handler.replace_text_in_range(None, "Z", window, cx);
    })?;
    assert_editor(h, cx, "aZf", 1, "overlapping reversed selections edit once")?;
    h.action(cx, Undo).await?;
    assert_editor(h, cx, "abcdef", 1, "overlap undo")?;

    h.edit_sql(cx, "A🦀\r\nB🦀\r\n")?;
    h.update(cx, |view, _, cx| {
        view.active_tab().unwrap().editor.update(cx, |editor, cx| {
            editor.set_selected_range(5..5, cx);
            editor.add_selection(12..12, cx);
            editor.add_selection(12..12, cx);
        });
    })?;
    h.action(cx, Backspace).await?;
    assert_editor(
        h,
        cx,
        "A\r\nB\r\n",
        2,
        "emoji deletion preserves CRLF and deduplicates carets",
    )?;
    h.action(cx, Undo).await?;
    assert_editor(h, cx, "A🦀\r\nB🦀\r\n", 2, "delete undo")?;
    multicaret_gestures(h, cx).await?;
    multicaret_scale(h, cx)?;
    println!(
        "PASS IDE-MC native actions, occurrence keymap, Unicode edits, marked-text commit/cancel, Undo/Redo, Escape and execution guard; OS IME NOT_RUN"
    );
    Ok(())
}

fn assert_editor(
    h: &NativeHarness,
    cx: &mut AsyncApp,
    expected: &str,
    count: usize,
    label: &str,
) -> Result<(), String> {
    h.update(cx, |view, _, cx| {
        let editor = view.active_tab().unwrap().editor.read(cx);
        require(
            editor.value().as_ref() == expected && editor.selection_count() == count,
            &format!(
                "{label}: expected {expected:?}/{count}, actual {:?}/{}",
                editor.value(),
                editor.selection_count()
            ),
        )
    })?
}

async fn multicaret_gestures(h: &NativeHarness, cx: &mut AsyncApp) -> Result<(), String> {
    use gpui_kit::InputEvent as _;
    use gpui_kit::component::input::Undo;
    h.edit_sql(cx, "first\nsecond\nthird")?;
    h.update(cx, |view, _, cx| {
        view.active_tab()
            .unwrap()
            .editor
            .update(cx, |editor, cx| editor.set_selected_range(8..8, cx));
    })?;
    h.handle
        .update(cx, |_, window, cx| window.draw(cx).clear(cx))
        .map_err(|e| e.to_string())?;
    let point = h.update(cx, |view, _, cx| {
        view.active_tab()
            .unwrap()
            .editor
            .read(cx)
            .cursor_layout()
            .unwrap()
            .0
            .center()
    })?;
    h.update(cx, |view, _, cx| {
        view.active_tab()
            .unwrap()
            .editor
            .update(cx, |editor, cx| editor.set_selected_range(0..0, cx));
    })?;
    for count in [2, 1] {
        h.handle
            .update(cx, |_, window, cx| {
                window.draw(cx).clear(cx);
                let modifiers = Modifiers {
                    alt: true,
                    shift: true,
                    ..Default::default()
                };
                window.dispatch_event(
                    MouseMoveEvent {
                        position: point,
                        pressed_button: None,
                        modifiers,
                    }
                    .to_platform_input(),
                    cx,
                );
                window.dispatch_event(
                    MouseDownEvent {
                        position: point,
                        button: MouseButton::Left,
                        modifiers,
                        click_count: 1,
                        first_mouse: false,
                    }
                    .to_platform_input(),
                    cx,
                );
                window.dispatch_event(
                    MouseUpEvent {
                        position: point,
                        button: MouseButton::Left,
                        modifiers,
                        click_count: 1,
                    }
                    .to_platform_input(),
                    cx,
                );
            })
            .map_err(|e| e.to_string())?;
        assert_editor(
            h,
            cx,
            "first\nsecond\nthird",
            count,
            "native Alt/Option+Shift+Click toggle",
        )?;
    }
    h.edit_sql(cx, "a b")?;
    h.update(cx, |view, window, cx| {
        let editor = view.active_tab().unwrap().editor.clone();
        editor.update(cx, |editor, cx| {
            editor.set_selected_range(1..1, cx);
            editor.add_selection(3..3, cx);
        });
        let mut handler = ElementInputHandler::new(window.bounds(), editor.clone());
        handler.replace_text_in_range(None, "ㅎ", window, cx);
        handler.replace_text_in_range(Some(4..5), "하", window, cx);
        handler.replace_text_in_range(Some(4..5), "한", window, cx);
    })?;
    assert_editor(
        h,
        cx,
        "a한 b한",
        2,
        "native Korean preceding-character rewrite",
    )?;
    h.action(cx, Undo).await?;
    assert_editor(h, cx, "a하 b하", 2, "rewrite undo remains atomic")?;

    // Never replace the local user's clipboard. Hosted runner owns its isolated desktop.
    if std::env::var("GITHUB_ACTIONS").as_deref() == Ok("true") {
        use gpui_kit::component::input::Paste;
        h.edit_sql(cx, "a b")?;
        h.update(cx, |view, _, cx| {
            view.active_tab().unwrap().editor.update(cx, |editor, cx| {
                editor.set_selected_range(0..1, cx);
                editor.add_selection(2..3, cx);
            });
            cx.write_to_clipboard(ClipboardItem::new_string("one\ntwo".into()));
        })?;
        h.action(cx, Paste).await?;
        assert_editor(
            h,
            cx,
            "one\ntwo one\ntwo",
            2,
            "whole multiline clipboard broadcast",
        )?;
        h.action(cx, Undo).await?;
        assert_editor(h, cx, "a b", 2, "paste one undo")?;
        println!("PASS IDE-MC hosted clipboard whole-payload broadcast");
    } else {
        println!("NOT_RUN IDE-MC clipboard: local user clipboard left unchanged");
    }
    Ok(())
}

fn multicaret_scale(h: &NativeHarness, cx: &mut AsyncApp) -> Result<(), String> {
    for count in [1, 10, 100] {
        let source = "SELECT 1;\n".repeat(10_000);
        h.edit_sql(cx, &source)?;
        h.update(cx, |view, window, cx| -> Result<(), String> {
            let editor = view.active_tab().unwrap().editor.clone();
            editor.update(cx, |editor, cx| {
                editor.set_selected_range(7..8, cx);
                for index in 1..count {
                    let start = index * (10_000 / count) * 10 + 7;
                    editor.add_selection(start..start + 1, cx);
                }
            });
            let mut handler = ElementInputHandler::new(window.bounds(), editor.clone());
            let mut timings = Vec::new();
            for _ in 0..20 {
                let start = Instant::now();
                handler.replace_text_in_range(None, "a", window, cx);
                timings.push(start.elapsed().as_micros());
            }
            require(editor.read(cx).value().matches('a').count() == count * 20, &format!("large-document input loss: {count} carets, {} inserted characters", editor.read(cx).value().matches('a').count()))?;
            require(editor.read(cx).selection_count() == count, "large-document selection count")?;
            timings.sort_unstable();
            println!("MEASURE IDE-MC native handler 10000 lines / {count} carets: p95={}us; debug build, excludes frame/OS IME; baseline comparison NOT_RUN", timings[18]);
            Ok(())
        })??;
    }
    Ok(())
}
