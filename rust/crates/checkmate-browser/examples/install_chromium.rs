//! Installe Chrome for Testing et imprime le chemin de l'executable.
//!
//! Usage : `cargo run -p checkmate-browser --example install_chromium [dossier]`.
//! Utilise par la CI pour exercer le vrai telechargement avant les tests CDP.

fn main() {
    let directory = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "target/chromium".to_owned());
    match checkmate_browser::download::ensure(std::path::Path::new(&directory)) {
        Ok(path) => println!("{}", path.display()),
        Err(error) => {
            eprintln!("installation Chromium impossible : {error}");
            std::process::exit(1);
        }
    }
}
