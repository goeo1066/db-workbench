// DB Workbench additions to gpui-base 0.12.0. See PATCHES.md.
struct WorksheetComposition {
    selections: Vec<CursorSelection>,
    primary: CursorSelection,
    original: String,
}

impl<M: InputModeKind> InputBaseState<M> {
    /// Enable the SQL worksheet's DataGrip gestures and atomic broadcast edits.
    /// Other inputs retain upstream behavior.
    pub fn worksheet_multicaret(mut self, enabled: bool) -> Self {
        self.worksheet_multicaret = enabled;
        self
    }

    /// Includes suspended secondary selections during native IME preedit.
    pub fn selection_count(&self) -> usize {
        self.worksheet_composition
            .as_ref()
            .map_or(self.selections.len(), |c| c.selections.len())
    }

    /// Byte ranges for diagnostics and accessibility, without exposing mutable cursors.
    pub fn selection_ranges(&self) -> Vec<Range<usize>> {
        self.selections.iter().map(|s| s.start..s.end).collect()
    }

    fn activate_worksheet_caret(&mut self, id: super::selection::CursorId) {
        let mut selections: Vec<_> = self.selections.iter().copied().collect();
        if let Some(index) = selections.iter().position(|s| s.id == id) {
            let active = selections.remove(index);
            selections.insert(0, active);
            self.selections.replace_all(selections);
        }
    }

    fn toggle_worksheet_caret(&mut self, offset: usize, cx: &mut Context<Self>) {
        if self.is_composing() {
            return;
        }
        let existing = self
            .selections
            .iter()
            .find(|s| s.is_empty() && s.end == offset)
            .map(|s| s.id);
        if let Some(id) = existing {
            if self.selections.len() > 1 {
                let remaining = self
                    .selections
                    .iter()
                    .filter(|s| s.id != id)
                    .copied()
                    .collect();
                self.undo_manager.break_transaction_coalescing();
                self.selections.replace_all(remaining);
                cx.notify();
            }
        } else {
            self.add_cursor_at(offset, cx);
            let id = self
                .selections
                .iter()
                .find(|s| s.is_empty() && s.end == offset)
                .map(|s| s.id);
            if let Some(id) = id {
                self.activate_worksheet_caret(id);
            }
        }
    }

    /// Select the next exact, case-sensitive occurrence, wrapping once.
    pub fn select_next_occurrence(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_composing() || !self.is_multi_line() {
            return;
        }
        if self.selected_range().is_empty() {
            self.select_word(self.cursor(), window, cx);
            return;
        }
        let selected = self.selected_text().to_string();
        if selected.is_empty() {
            return;
        }
        let text = self.text.to_string();
        let current = self.selected_range();
        let next = text
            .match_indices(&selected)
            .map(|(start, _)| start..start + selected.len())
            .filter(|range| {
                !self
                    .selections
                    .iter()
                    .any(|s| s.start < range.end && range.start < s.end)
            })
            .min_by_key(|range| (range.start < current.end, range.start));
        if let Some(range) = next {
            self.add_selection(range, cx);
        }
    }

    // Only the primary preedit is visible to the platform. On confirmation,
    // add the same final text at the other original ranges inside the open IME
    // undo transaction. Intermediate syllables never touch secondary targets.
    fn finish_worksheet_composition(
        &mut self,
        committed: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(composition) = self.worksheet_composition.take() else {
            return;
        };
        let primary = composition.primary;
        let delta = committed.len() as isize - (primary.end - primary.start) as isize;
        let mut edits = Vec::with_capacity(composition.selections.len());
        for selection in &composition.selections {
            let range = if selection.id == primary.id {
                primary.start..primary.start + committed.len()
            } else if selection.start >= primary.end {
                selection.start.saturating_add_signed(delta)
                    ..selection.end.saturating_add_signed(delta)
            } else {
                selection.start..selection.end
            };
            edits.push((range, committed.to_owned()));
        }
        edits.sort_by_key(|(range, _)| range.start);
        self.replace_worksheet_ranges(&edits, window, cx);
        self.undo_manager.record_selections(
            composition.selections,
            self.selections.iter().copied().collect(),
        );
    }

    fn cancel_worksheet_composition(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(composition) = self.worksheet_composition.take() else {
            return;
        };
        let start = composition.primary.start;
        // Upstream removed the marked text. Restore the replaced selection too.
        self.replace_text_in_ranges(&[(start..start, composition.original)], window, cx);
        self.selections.replace_all(composition.selections.clone());
        self.undo_manager
            .record_selections(composition.selections.clone(), composition.selections);
    }

    // Batch edits whose source ranges differ from collapsed primary caret ranges
    // must preserve the primary caret identity spatially (native IME addresses it).
    fn replace_worksheet_ranges(
        &mut self,
        edits: &[(Range<usize>, String)],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let cursor = self.cursor();
        let delta: isize = edits
            .iter()
            .filter(|(range, _)| range.end <= cursor)
            .map(|(range, text)| text.len() as isize - range.len() as isize)
            .sum();
        let target = cursor.saturating_add_signed(delta);
        self.replace_text_in_ranges(edits, window, cx);
        let id = self
            .selections
            .iter()
            .find(|s| s.is_empty() && s.end == target)
            .map(|s| s.id);
        if let Some(id) = id {
            self.activate_worksheet_caret(id);
        }
        let selections = self.selections.iter().copied().collect::<Vec<_>>();
        self.undo_manager
            .record_selections(selections.clone(), selections);
    }

    // macOS Korean input can rewrite the preceding committed character using
    // insertText(range), rather than setMarkedText. Broadcast only when every
    // target contains exactly that same source text; never rewrite unrelated SQL.
    fn worksheet_rewrite(
        &mut self,
        range_utf16: Option<&Range<usize>>,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.worksheet_multicaret
            || self.selections.is_single()
            || self.is_composing()
            || self.replaying_history
            || self.undo_manager.is_ignoring()
        {
            return false;
        }
        let Some(range_utf16) = range_utf16 else {
            return false;
        };
        let range = self.range_from_utf16(range_utf16);
        let primary = self.active_selection();
        if !primary.is_empty() || range.end != primary.end || range.is_empty() {
            return false;
        }
        let original = self.text.slice(range.clone()).to_string();
        if original.chars().count() != 1
            || text.chars().count() != 1
            || original.contains(['\n', '\r'])
            || text.contains(['\n', '\r'])
        {
            return false;
        }
        let document = self.text.to_string();
        let mut edits = Vec::new();
        for selection in self.selections.iter() {
            if !selection.is_empty() || selection.end < range.len() {
                return true;
            }
            let target = selection.end - range.len()..selection.end;
            if !document.is_char_boundary(target.start)
                || self.text.slice(target.clone()).to_string() != original
            {
                return true;
            }
            edits.push((target, text.to_owned()));
        }
        edits.sort_by_key(|(range, _)| range.start);
        self.undo_manager.set_pending_intent(EditIntent::Atomic);
        self.replace_worksheet_ranges(&edits, window, cx);
        true
    }
}
