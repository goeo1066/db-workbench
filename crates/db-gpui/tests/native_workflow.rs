#![allow(dead_code, unused_imports)]
//! Native GPUI integration executable. Uses production view/controllers and a real
//! bundled JDBC worker, without modifying the production entry point.
#[path = "../src/actions.rs"]
mod actions;
#[path = "../src/forms.rs"]
mod forms;
#[path = "../src/grid.rs"]
mod grid;
#[path = "../src/parameters.rs"]
mod parameters;
#[path = "../src/sql_file.rs"]
mod sql_file;
mod app {
    include!("../src/app.rs");
    include!("support/native_driver.rs");
    include!("support/multicaret.rs");
    include!("support/multicaret_soak.rs");
    include!("support/stability.rs");
    include!("support/recovery_retry.rs");
    include!("support/postgres.rs");
    include!("support/routine_panel.rs");
    include!("support/remembered.rs");
    include!("support/driver_catalog.rs");

    include!("support/grid_driver.rs");
    include!("support/table_data_driver.rs");
}
fn main() {
    app::native_test_main();
}
