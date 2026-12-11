//! Instance unique de la coquille.
//!
//! Un second lancement ne doit pas ouvrir une deuxieme fenetre : il demande a
//! la premiere de revenir au premier plan, puis sort. Le verrou est le port
//! d'ecoute lui-meme : un seul processus peut lier un port de la plage derivee
//! du dossier de donnees. Aucun fichier temporaire, donc aucun verrou perime
//! apres un plantage.

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::io::{BufRead, BufReader, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread::JoinHandle;
use std::time::Duration;

/// Message qu'un second lancement envoie pour demander le premier plan.
const FOCUS_MESSAGE: &str = "checkmate-focus";
/// Message d'un second lancement qui demande l'assistant de configuration.
const SETUP_MESSAGE: &str = "checkmate-setup";
/// Reponse du processus qui possede la fenetre.
const FOCUS_REPLY: &str = "ok";

/// Demande adressee a l'instance qui possede la fenetre.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InstanceRequest {
    /// Revenir au premier plan.
    Focus,
    /// Ouvrir l'assistant de configuration dans la fenetre existante.
    Setup,
}
/// Debut de la plage de ports reservee a l'instance unique de l'interface.
const PORT_BASE: u16 = 39_000;
/// Plage distincte pour le moteur de surveillance.
///
/// Sans elle, `checkmate run` occupe le verrou de l'interface et
/// `checkmate-ui` croit qu'une fenetre est deja ouverte : il demande le focus
/// au moteur, qui l'ignore, puis sort sans rien afficher.
const WATCHER_PORT_BASE: u16 = 39_100;
/// Nombre de ports essayes avant de renoncer au verrou.
const PORT_COUNT: u16 = 32;
/// Delai maximal d'une demande de focalisation.
const CONNECT_TIMEOUT: Duration = Duration::from_millis(250);

/// Resultat d'une tentative d'instance unique.
pub enum Acquisition {
    /// Ce processus possede la fenetre et doit ecouter les demandes de focus.
    Primary(InstanceGuard),
    /// Une autre instance possede deja la fenetre.
    Existing,
    /// Aucun port n'est disponible, le lancement continue sans verrou.
    Unavailable,
}

/// Verrou vivant tant que la fenetre existe.
///
/// Le champ `events` remonte une demande de focalisation ; le `Drop` arrete le
/// thread d'ecoute et libere le port.
pub struct InstanceGuard {
    events: Receiver<InstanceRequest>,
    stop: Arc<AtomicBool>,
    port: u16,
    thread: Option<JoinHandle<()>>,
}

impl InstanceGuard {
    /// Rend la demande en attente, ou `None` si aucune n'est arrivee.
    #[must_use]
    pub fn take_request(&self) -> Option<InstanceRequest> {
        self.events.try_recv().ok()
    }
}

impl Drop for InstanceGuard {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        // Debloque l'accept bloquant du thread d'ecoute.
        let address = SocketAddr::from((Ipv4Addr::LOCALHOST, self.port));
        let _ = TcpStream::connect_timeout(&address, CONNECT_TIMEOUT);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// Tente de devenir l'instance unique de la coquille.
#[must_use]
pub fn acquire() -> Acquisition {
    acquire_on(&candidate_ports())
}

/// Tente de devenir l'instance unique du moteur de surveillance.
///
/// Le moteur a sa propre plage : l'interface garde la sienne pour pouvoir
/// s'ouvrir pendant que la surveillance tourne.
#[must_use]
pub fn acquire_watcher() -> Acquisition {
    acquire_on(&watcher_ports())
}

/// Demande a l'instance existante de revenir au premier plan.
///
/// Rend `true` quand un processus a repondu, `false` si aucun ne repond.
#[must_use]
pub fn request_focus() -> bool {
    candidate_ports().iter().any(|port| focus_on(*port))
}

/// Demande a l'instance existante d'ouvrir l'assistant de configuration.
///
/// Rend `true` quand un processus a repondu, `false` si aucun ne repond.
#[must_use]
pub fn request_setup() -> bool {
    candidate_ports().iter().any(|port| setup_on(*port))
}

/// Ports derives du dossier de donnees, stables d'un lancement a l'autre.
#[must_use]
pub fn candidate_ports() -> Vec<u16> {
    ports_for(&data_seed())
}

/// Vrai si une coquille ecoute deja, sans lui demander le premier plan.
///
/// `acquire()` envoie une demande de focus a l'instance existante ; la
/// fenetre de signature ne doit pas ramener le tableau de bord au passage.
#[must_use]
pub fn dashboard_running() -> bool {
    candidate_ports().iter().any(|port| probe(*port))
}

/// Vrai si un moteur de surveillance ecoute sur ses ports reserves.
///
/// Sert a l'icone : depuis la suppression du serveur local, `runtime.json`
/// n'existe plus, le verrou d'instance reste la seule preuve de vie.
#[must_use]
pub fn watcher_alive() -> bool {
    watcher_ports().iter().any(|port| probe(*port))
}

fn probe(port: u16) -> bool {
    let address = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    TcpStream::connect_timeout(&address, CONNECT_TIMEOUT).is_ok()
}

fn watcher_ports() -> Vec<u16> {
    ports_for_base(WATCHER_PORT_BASE, &data_seed())
}

fn data_seed() -> String {
    crate::data_dir().map_or_else(
        || std::env::consts::OS.to_owned(),
        |dir| dir.display().to_string(),
    )
}

fn ports_for(seed: &str) -> Vec<u16> {
    ports_for_base(PORT_BASE, seed)
}

fn ports_for_base(base: u16, seed: &str) -> Vec<u16> {
    let mut hasher = DefaultHasher::new();
    seed.hash(&mut hasher);
    let offset = u16::try_from(hasher.finish() % u64::from(PORT_COUNT)).unwrap_or(0);
    (0..PORT_COUNT)
        .map(|index| base + (offset + index) % PORT_COUNT)
        .collect()
}

fn acquire_on(ports: &[u16]) -> Acquisition {
    for port in ports {
        let Ok(listener) = bind(*port) else {
            // Un port deja pris peut appartenir a l'instance qui vient de
            // demarrer : on lui demande le focus avant d'essayer le suivant.
            // Sans ce passage par `focus_on`, deux lancements simultanes
            // pouvaient chacun lier un port different et ouvrir deux fenetres.
            if focus_on(*port) {
                return Acquisition::Existing;
            }
            continue;
        };
        let (events, receiver) = channel();
        let stop = Arc::new(AtomicBool::new(false));
        let port = listener
            .local_addr()
            .map_or(*port, |address| address.port());
        let thread = spawn_listener(listener, events, stop.clone());
        return Acquisition::Primary(InstanceGuard {
            events: receiver,
            stop,
            port,
            thread: Some(thread),
        });
    }
    Acquisition::Unavailable
}

fn bind(port: u16) -> std::io::Result<TcpListener> {
    let address = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    TcpListener::bind(address)
}

fn spawn_listener(
    listener: TcpListener,
    events: Sender<InstanceRequest>,
    stop: Arc<AtomicBool>,
) -> JoinHandle<()> {
    std::thread::spawn(move || {
        // Accept bloquant : le repos ne coute rien. Le Drop du garde ouvre une
        // connexion locale pour debloquer l'accept et arreter le thread.
        while !stop.load(Ordering::Acquire) {
            let Ok((stream, _)) = listener.accept() else {
                break;
            };
            if stop.load(Ordering::Acquire) {
                break;
            }
            let _ = serve(stream, &events);
        }
    })
}

fn serve(mut stream: TcpStream, events: &Sender<InstanceRequest>) -> bool {
    let _ = stream.set_read_timeout(Some(CONNECT_TIMEOUT));
    let _ = stream.set_write_timeout(Some(CONNECT_TIMEOUT));
    let mut line = String::new();
    let mut reader = BufReader::new(match stream.try_clone() {
        Ok(clone) => clone,
        Err(_) => return false,
    });
    if reader.read_line(&mut line).is_err() {
        return false;
    }
    let Some(request) = request_from_message(line.trim()) else {
        return false;
    };
    if events.send(request).is_err() {
        return false;
    }
    stream
        .write_all(format!("{FOCUS_REPLY}\n").as_bytes())
        .is_ok()
}

fn request_from_message(message: &str) -> Option<InstanceRequest> {
    match message {
        FOCUS_MESSAGE => Some(InstanceRequest::Focus),
        SETUP_MESSAGE => Some(InstanceRequest::Setup),
        _ => None,
    }
}

fn focus_on(port: u16) -> bool {
    send_request(port, FOCUS_MESSAGE)
}

fn setup_on(port: u16) -> bool {
    send_request(port, SETUP_MESSAGE)
}

fn send_request(port: u16, message: &str) -> bool {
    let address = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    let Ok(mut stream) = TcpStream::connect_timeout(&address, CONNECT_TIMEOUT) else {
        return false;
    };
    let _ = stream.set_read_timeout(Some(CONNECT_TIMEOUT));
    let _ = stream.set_write_timeout(Some(CONNECT_TIMEOUT));
    if stream.write_all(format!("{message}\n").as_bytes()).is_err() {
        return false;
    }
    let mut reply = String::new();
    match BufReader::new(stream).read_line(&mut reply) {
        Ok(_) => reply.trim() == FOCUS_REPLY,
        Err(_) => false,
    }
}

#[cfg(test)]
mod tests {
    use super::{
        Acquisition, FOCUS_MESSAGE, InstanceRequest, SETUP_MESSAGE, acquire_on, focus_on,
        ports_for, serve,
    };
    use std::io::{BufRead, BufReader, Write};
    use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
    use std::sync::mpsc::channel;
    use std::time::Duration;

    #[test]
    fn les_ports_derives_sont_stables_et_dans_la_plage() {
        let first = ports_for("checkmate-instance-test");
        assert_eq!(first, ports_for("checkmate-instance-test"));
        assert_eq!(first.len(), super::PORT_COUNT as usize);
        assert!(
            first.iter().all(
                |port| (super::PORT_BASE..super::PORT_BASE + super::PORT_COUNT).contains(port)
            )
        );
        let mut sorted = first.clone();
        sorted.sort_unstable();
        sorted.dedup();
        assert_eq!(sorted.len(), first.len());
        assert_ne!(first, ports_for("un-autre-dossier"));
    }

    fn free_port() -> u16 {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("port libre");
        listener.local_addr().expect("adresse").port()
    }

    #[test]
    fn le_moteur_et_l_interface_ne_partagent_aucun_port() {
        let interface = super::candidate_ports();
        let moteur = super::watcher_ports();
        assert_eq!(moteur.len(), super::PORT_COUNT as usize);
        assert!(moteur.iter().all(|port| !interface.contains(port)));
    }

    #[test]
    fn un_second_lancement_focalise_le_premier() {
        let port = free_port();
        let Acquisition::Primary(guard) = acquire_on(&[port]) else {
            panic!("le premier processus doit posseder le verrou");
        };
        assert!(guard.take_request().is_none());
        let second = acquire_on(&[port]);
        assert!(matches!(second, Acquisition::Existing));
        assert_eq!(guard.take_request(), Some(InstanceRequest::Focus));
        drop(guard);
        let after = acquire_on(&[port]);
        assert!(matches!(after, Acquisition::Primary(_)));
    }

    #[test]
    fn deux_lancements_simultanes_n_ouvrent_qu_une_fenetre() {
        use std::sync::{Arc, Barrier};

        let port = free_port();
        let barrier = Arc::new(Barrier::new(2));
        let mut threads = Vec::new();
        for _ in 0..2 {
            let barrier = Arc::clone(&barrier);
            threads.push(std::thread::spawn(move || {
                barrier.wait();
                acquire_on(&[port])
            }));
        }
        let results: Vec<Acquisition> = threads
            .into_iter()
            .map(|thread| thread.join().expect("lancement"))
            .collect();
        let primaries = results
            .iter()
            .filter(|result| matches!(result, Acquisition::Primary(_)))
            .count();
        let existing = results
            .iter()
            .filter(|result| matches!(result, Acquisition::Existing))
            .count();
        assert_eq!(
            (primaries, existing),
            (1, 1),
            "un lancement simultane doit rejoindre l'instance deja ouverte"
        );
    }

    #[test]
    fn le_focus_ignore_un_port_etranger() {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("port libre");
        let port = listener.local_addr().expect("adresse").port();
        std::thread::spawn(move || {
            if let Ok((mut stream, _)) = listener.accept() {
                let mut line = String::new();
                let _ = BufReader::new(stream.try_clone().expect("clone")).read_line(&mut line);
                let _ = stream.write_all(b"non\n");
            }
        });
        assert!(!focus_on(port));
    }

    #[test]
    fn une_requete_valide_est_acceptee() {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("port libre");
        let port = listener.local_addr().expect("adresse").port();
        let (events, receiver) = channel();
        std::thread::spawn(move || {
            let (stream, _) = listener.accept().expect("connexion");
            assert!(serve(stream, &events));
        });
        let mut stream = TcpStream::connect_timeout(
            &SocketAddr::from((Ipv4Addr::LOCALHOST, port)),
            Duration::from_secs(1),
        )
        .expect("connexion");
        stream
            .write_all(format!("{FOCUS_MESSAGE}\n").as_bytes())
            .expect("envoi");
        let mut reply = String::new();
        BufReader::new(stream)
            .read_line(&mut reply)
            .expect("lecture");
        assert_eq!(reply.trim(), "ok");
        assert_eq!(
            receiver.recv_timeout(Duration::from_secs(1)),
            Ok(InstanceRequest::Focus)
        );
    }

    #[test]
    fn une_demande_de_configuration_est_acceptee() {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("port libre");
        let port = listener.local_addr().expect("adresse").port();
        let (events, receiver) = channel();
        std::thread::spawn(move || {
            let (stream, _) = listener.accept().expect("connexion");
            assert!(serve(stream, &events));
        });
        let mut stream = TcpStream::connect_timeout(
            &SocketAddr::from((Ipv4Addr::LOCALHOST, port)),
            Duration::from_secs(1),
        )
        .expect("connexion");
        stream
            .write_all(format!("{SETUP_MESSAGE}\n").as_bytes())
            .expect("envoi");
        let mut reply = String::new();
        BufReader::new(stream)
            .read_line(&mut reply)
            .expect("lecture");
        assert_eq!(reply.trim(), "ok");
        assert_eq!(
            receiver.recv_timeout(Duration::from_secs(1)),
            Ok(InstanceRequest::Setup)
        );
    }
}
