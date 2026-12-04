fn main() {
    #[cfg(windows)]
    {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("src/assets/covil.ico");
        res.set("ProductName", "Covil");
        res.set("FileDescription", "Covil — chat, voz e transmissão de tela P2P");
        if let Err(e) = res.compile() {
            println!("cargo:warning=winresource falhou: {e}");
        }
    }
}
