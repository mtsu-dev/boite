//! Gives the program its icon, which Windows shows in the task bar and beside its file.

fn main() {
    println!("cargo:rerun-if-changed=icons/boite.ico");
    #[cfg(windows)]
    if let Err(error) = winresource::WindowsResource::new().set_icon("icons/boite.ico").compile() {
        println!("cargo:warning=the program has no icon: {error}");
    }
}
