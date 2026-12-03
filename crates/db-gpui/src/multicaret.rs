// SQL-editor-only action glue; the native editor owns selections, IME and history.
impl Workbench {
    fn select_next_occurrence(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.form.is_some() || self.settings.is_some() || self.show_drivers {
            return;
        }
        let Some(tab) = self.active_tab() else {
            return;
        };
        let editor = tab.editor.clone();
        editor.update(cx, |editor, cx| {
            editor.focus(window, cx);
            editor.select_next_occurrence(window, cx);
        });
    }
}
