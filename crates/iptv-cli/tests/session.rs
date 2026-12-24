//! Le programme entier, piloté par son entrée comme au clavier. Pas sous
//! Windows : le compte d'essai irait dans le vrai coffre de la machine.
#![cfg(not(windows))]
#[path = "../../iptv-core/tests/support/mod.rs"]
mod support;
use std::{
    io::Write,
    process::{Command, Stdio},
};
use support::*;

fn run(provider: &Provider, folder: &std::path::Path, commands: &str) -> String {
    let mut child = Command::new(env!("CARGO_BIN_EXE_iptv"))
        .env("IPTV_DOSSIER", folder)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let input = format!("ajouter\n1\nMaison\n{}\n{USER}\n{PASSWORD}\n{commands}quitter\n", provider.address);
    child.stdin.take().unwrap().write_all(input.as_bytes()).unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success());
    String::from_utf8(output.stdout).unwrap()
}

#[test]
fn a_whole_session_from_the_account_to_the_episodes() {
    let provider = Provider::start();
    let folder = tempfile::tempdir().unwrap();
    let text = run(
        &provider,
        folder.path(),
        "\
        compte\nfilms\nouvrir 1\nchercher spider man\nfavori 1\nfavoris\nouvrir 1\n\
        series\nouvrir 1\nouvrir 1\nlire 99\nreprendre\nadulte\n2580\nadulte\n0000\nfilms\nn'importe quoi\n",
    );
    for expected in [
        "2 chaînes, 4 films et 1 séries",
        "Abonnement actif.",
        "1. Action (4)",
        "1. Spider-Man: No Way Home [film]",
        "« Spider-Man » fait maintenant partie des favoris.",
        "2:00:00",
        "1. Le Bureau [série]",
        "4. S2 E01 Ep 501",
        "À regarder : lire 1",
        "Ce numéro n'est pas dans la dernière liste.",
        "Rien en cours.",
        "Verrou adulte activé.",
        "Wrong code",
        "Commande inconnue : n'importe.",
    ] {
        assert!(text.contains(expected), "« {expected} » manque dans :\n{text}");
    }
    assert!(!text.contains(PASSWORD));
}
