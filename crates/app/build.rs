fn main() {
    println!("cargo:rerun-if-changed=../../assets/icon.ico");
    // The icon of the .exe file, when building on Windows.
    #[cfg(windows)]
    {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("../../assets/icon.ico");
        res.compile().expect("the icon could not be put into the program");
    }
}
