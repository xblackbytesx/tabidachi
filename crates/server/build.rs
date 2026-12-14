// `sqlx::migrate!` embeds the migrations at compile time; without this,
// an incremental build can miss a newly added migration file.
fn main() {
    println!("cargo:rerun-if-changed=migrations");
}
