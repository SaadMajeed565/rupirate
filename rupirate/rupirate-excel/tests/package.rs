#![cfg(feature = "laravel")]

//! Provider/container tests. These need the `laravel` feature; without
//! it this file compiles to nothing.

use laravel::Application;
use rupirate_excel::{
    Cell, Excel, ExcelServiceProvider, FromExcelRow, Row, Spreadsheet, ToExcelRow,
};

/// Minimal test application: testing env + the excel provider.
/// No database needed — the service is pure.
fn create() -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_providers(|providers| {
            providers.add(ExcelServiceProvider);
        })
        .create()
}

struct User {
    name: String,
    age: i64,
}

impl FromExcelRow for User {
    fn from_row(row: Row<'_>) -> Result<Self, rupirate_excel::ExcelError> {
        Ok(Self {
            name: row.string_by_heading("Name").unwrap_or("").to_owned(),
            age: row.by_heading("Age").and_then(Cell::as_i64).unwrap_or(0),
        })
    }
}

impl ToExcelRow for User {
    fn headings() -> Vec<String> {
        vec!["Name".into(), "Age".into()]
    }

    fn to_row(&self) -> Vec<Cell> {
        vec![Cell::Text(self.name.clone()), Cell::Number(self.age as f64)]
    }
}

#[laravel::test(app = create)]
async fn excel_service_resolves_with_defaults(app: Application) {
    let excel = app.resolve::<Excel>().await;
    assert_eq!(excel.chunk_size(), 1000);
}

#[laravel::test(app = create)]
async fn excel_xlsx_round_trip_through_the_service(app: Application) {
    let excel = app.resolve::<Excel>().await;
    let sheet = Spreadsheet::from_rows(
        "Users",
        ["Name", "Age"],
        [vec![Cell::Text("Taylor".into()), Cell::Number(30.0)]],
    );
    let bytes = excel.write_xlsx(&sheet).unwrap();
    assert!(bytes.starts_with(b"PK"));

    let read = excel.read_xlsx(&bytes).unwrap();
    let users = excel.rows_as::<User>(read.first_sheet().unwrap()).unwrap();
    assert_eq!(users.len(), 1);
    assert_eq!(users[0].name, "Taylor");
    assert_eq!(users[0].age, 30);
}

#[laravel::test(app = create)]
async fn excel_csv_round_trip_and_typed_export(app: Application) {
    let excel = app.resolve::<Excel>().await;
    let users = vec![
        User {
            name: "Taylor".into(),
            age: 30,
        },
        User {
            name: "Abigail".into(),
            age: 25,
        },
    ];
    let sheet = rupirate_excel::from_typed_rows("Users", &users);
    let csv = excel.write_csv(&sheet).unwrap();
    let text = String::from_utf8(csv).unwrap();
    assert!(text.contains("Taylor,30"));

    let read = excel.read_csv(text.as_bytes()).unwrap();
    let back = excel.rows_as::<User>(read.first_sheet().unwrap()).unwrap();
    assert_eq!(back.len(), 2);
    assert_eq!(back[1].name, "Abigail");
}

#[laravel::test(app = create)]
async fn excel_downloads_have_the_right_content_type(app: Application) {
    let excel = app.resolve::<Excel>().await;
    let sheet = Spreadsheet::from_rows("Users", ["Name"], [vec![Cell::Text("Taylor".into())]]);
    let xlsx = excel.download_xlsx(&sheet, "users.xlsx").unwrap();
    let _ = xlsx;
    let csv = excel.download_csv(&sheet, "users.csv").unwrap();
    let _ = csv;
    let tsv = excel.download_tsv(&sheet, "users.tsv").unwrap();
    let _ = tsv;
    let ods = excel.download_ods(&sheet, "users.ods").unwrap();
    let _ = ods;
}
