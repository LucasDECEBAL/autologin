//! Ressources Windows : l'icone CheckMate des binaires.
//!
//! Sans elle, la fenetre et la barre des taches n'ont aucune icone. Sur les
//! autres cibles, `embed_resource::compile` ne fait rien.

use std::path::Path;

fn main() {
    let manifest = std::env::var("CARGO_MANIFEST_DIR").expect("dossier du paquet");
    let icon = Path::new(&manifest).join("../../../watcher/assets/checkmate.ico");
    println!("cargo:rerun-if-changed={}", icon.display());
    let out = std::env::var("OUT_DIR").expect("dossier de sortie");
    let resource = Path::new(&out).join("checkmate.ico.rc");
    std::fs::write(
        &resource,
        format!("IDI_ICON1 ICON \"{}\"\n", icon.display()),
    )
    .expect("ressource ecrite");
    let _ = embed_resource::compile(&resource, embed_resource::NONE);
}
