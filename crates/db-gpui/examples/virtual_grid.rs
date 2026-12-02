use gpui_kit::component::{
    ActiveTheme, StyledExt,
    input::{Editor, EditorState},
    table::{Column, DataTable, TableDelegate, TableState},
};
use gpui_kit::*;

struct PreviewRows;
impl TableDelegate for PreviewRows {
    fn columns_count(&self, _: &App) -> usize {
        20
    }
    fn rows_count(&self, _: &App) -> usize {
        100_000
    }
    fn column(&self, index: usize, _: &App) -> Column {
        Column::new(format!("column-{index}"), format!("column_{}", index + 1)).width(160.)
    }
    fn render_td(
        &mut self,
        row: usize,
        col: usize,
        _: &mut Window,
        _: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        if col == 0 {
            format!("{}", row + 1)
        } else {
            format!("한글 • row {row} col {col}")
        }
    }
}
struct Prototype {
    editor: Entity<EditorState>,
    table: Entity<TableState<PreviewRows>>,
}
impl Render for Prototype {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .v_flex()
            .size_full()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .child(
                div()
                    .h_10()
                    .px_4()
                    .content_center()
                    .child("DB Workbench · UI validation · synthetic data, no database"),
            )
            .child(Editor::new(&self.editor).h(px(280.)))
            .child(div().flex_1().min_h_0().child(DataTable::new(&self.table)))
    }
}
fn main() {
    gpui_kit::application().with_assets(gpui_kit::assets::Assets).run(|cx| {
        gpui_kit::init(cx);
        let bounds = Bounds::centered(None, size(px(1280.), px(840.)), cx);
        gpui_kit::open_window(WindowOptions { window_bounds: Some(WindowBounds::Windowed(bounds)), ..Default::default() }, cx, |window, cx| {
            cx.new(|cx| Prototype {
                editor: cx.new(|cx| EditorState::new(window, cx).language("sql").line_number(true).default_value("-- 한글 입력 검증 / synthetic grid below\nSELECT 1 AS value;\n")),
                table: cx.new(|cx| TableState::new(PreviewRows, window, cx)),
            })
        }).expect("open UI prototype");
        cx.activate(true);
    });
}
