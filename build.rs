fn main() {
    winresource::WindowsResource::new()
        .set_icon("assets/velours.ico")
        .set("ProductName", "Velours")
        .set("FileDescription", "Velours")
        .compile()
        .expect("embedding the icon");
}
