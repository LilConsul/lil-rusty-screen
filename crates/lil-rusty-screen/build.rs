use lrs_program::describe;

fn main() {
    describe("lil-rusty-screen", "lil-rusty-screen console");
    describe("lil-rusty-screen-monitor", "lil-rusty-screen monitor");
    // Windows would load them at the start, though only the short processes of `errand.rs` need them.
    for library in ["winhttp.dll", "bcrypt.dll"] {
        println!("cargo:rustc-link-arg-bins=/DELAYLOAD:{library}");
    }
    println!("cargo:rustc-link-arg-bins=delayimp.lib");
}
