//! The lobby on the network, and its C ABI (`include/port/pbnet.h`) for the online menu (N7).
//!
//! A [`Lobby`] is a tokio task driving [`lobby::Host`] or [`lobby::Guest`] over `transport::Peer<Msg>`:
//!
//! - **Host**: binds an endpoint, shows its ticket (and a short code, republished while the lobby is open), accepts
//!   joiners; each connection gets a task that feeds its messages into the `Host` and writes what the `Host` sends
//!   it. A connection that ends is [`Host::gone`] (its seats open again before the start).
//! - **Guest**: dials the code, says Hello, and keeps the `Guest`'s view of the room. A refusal, the host's Leave or
//!   a lost connection before the start closes the lobby with the reason in words.
//!
//! Both sides keep everything the menu needs in one [`Shared`] behind a mutex; the menu's commands (picks, ready,
//! settings, start) run on the caller's thread against it, so they answer at once, and only bytes go through the
//! tasks. The menu polls [`Snapshot`] (as JSON in C) when [`Snapshot::gen`] moved.
//!
//! At the start the lockstep runs on the same connections ([`Wire`]): datagrams, addressed by line-up index
//! ([`Room::peers`]), guest to guest through the host. The host picks the input delay from its connections' round
//! trips and puts it in the final room; every peer then hands its [`Config`] and [`Wire`] to the [`Starter`]
//! (`lockstep_c::start` in C).
//!
//! A drop after the start never ends the match (N10, [`crate::recover`]): a guest redials the host and rejoins with
//! its token, and the host either routes its line-up index to the new connection (the lockstep resumes on the same
//! frame) or has every peer reload the last checkpoint on a new session (the epoch in front of every lockstep
//! datagram). A reload holds the lockstep until the game took the room (`pbnet_recover_go`).
//!
//! On a shared network an open host lobby puts a [`Listing`] in its endpoint's mDNS record
//! ([`Transport::set_lan_listing`]), kept to the room's open seats and taken down at the start or close. A [`Browse`]
//! binds an endpoint with no lobby to hear them ([`Transport::lan`]); a join then takes that endpoint over.

use std::collections::BTreeMap;
use std::ffi::{c_char, CStr};
use std::future::Future;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, SystemTime};

use serde::{Deserialize, Serialize};
use tokio::runtime::{Handle, Runtime};
use tokio::sync::{mpsc, oneshot};

use crate::codes;
use crate::desync;
use crate::lobby::{Event, Guest, Host, Ident, Msg, Pick, Player, Room, To, CPU, HOST, SEATS};
use crate::lockstep::{self, delay_for, Config, NO_PEER};
use crate::lockstep_c;
use crate::recover::{self, Book, Outcome, Rejoin, Status};
// N96: on the desktop iroh or WebRTC per lobby (`link.rs`); in the browser WebRTC (`rtc.rs`)
use crate::link::{datagram, undatagram, Incoming, LanHost, Peer, Relay, Transport};

/// No lobby.
pub const PBNET_LOBBY_NONE: i32 = 0;
/// Binding the endpoint (host) or dialling and waiting to be seated (guest).
pub const PBNET_LOBBY_CONNECTING: i32 = 1;
/// Hosting, or seated in the host's room.
pub const PBNET_LOBBY_OPEN: i32 = 2;
/// The match started: the room is final.
pub const PBNET_LOBBY_STARTED: i32 = 3;
/// Over (refused, the host left, the connection failed): the snapshot's `error` says why.
pub const PBNET_LOBBY_CLOSED: i32 = 4;

/// How long a refused joiner's connection stays up so the refusal arrives.
const REFUSED_LINGER: Duration = Duration::from_secs(2);
/// How long a leaving side waits for its Leave to go out before closing.
const LEAVE_LINGER: Duration = Duration::from_millis(300);
/// How often the host reads a guest connection's round trip (for the input delay).
const RTT_EVERY: Duration = Duration::from_millis(250);
/// N10: how long a guest whose connection to the host dropped mid-match waits between dials.
const REDIAL_EVERY: Duration = Duration::from_secs(2);

/// The lockstep's datagram outboxes by line-up index (host: each guest's connection, None for itself; guest: the
/// host's alone): shared with the lobby so a reconnect points an index at the new connection (N10).
pub type Routes = Arc<Mutex<Vec<Option<mpsc::UnboundedSender<Vec<u8>>>>>>;

/// Holds the game's lockstep while a reload is set up (N10; `lockstep_c::hold` in C).
pub type Holder = Arc<dyn Fn() + Send + Sync>;

/// Takes the lockstep a started lobby made: this machine's line-up and the wire to the others.
pub type Starter = Arc<dyn Fn(Config, Wire) + Send + Sync>;

/// The process's lockstep session ([`lockstep_c::start`]): the C ABI's starter.
pub fn global_starter() -> Starter {
    Arc::new(|cfg, wire| lockstep_c::start(cfg, Box::new(wire)))
}

/// The lockstep's datagrams on the lobby's connections.
///
/// On the wire each is a [`datagram`] whose peer name is a line-up index in decimal (the sender's from the host,
/// the receiver's to it), not an endpoint ID: a lockstep datagram with a full backlog is ~1075 bytes, and 64
/// characters of ID would push it past [`crate::transport::DATAGRAM_MAX`] (lost every time, so the stall that made
/// the backlog would never end). The host delivers its own and relays guest to guest, renamed to the sender.
pub struct Wire {
    /// Host: each guest's datagram outbox by line-up index (None for the host); guest: the host's, alone.
    out: Routes,
    host: bool,
    inbox: mpsc::UnboundedReceiver<(u8, Vec<u8>)>,
    /// The session's number (N10): in front of every datagram ([`recover::tag`]); the inbox has this epoch's only.
    epoch: u32,
}

impl lockstep::Transport for Wire {
    fn send(&mut self, to: u8, d: &[u8]) {
        let (via, name) = if self.host { (to as usize, "0".to_string()) } else { (0, to.to_string()) };
        let tx = self.out.lock().unwrap_or_else(|e| e.into_inner()).get(via).cloned().flatten();
        if let Some(tx) = tx {
            let _ = tx.send(datagram(&name, &recover::tag(self.epoch, d)));
        }
    }

    fn recv(&mut self) -> Option<(u8, Vec<u8>)> {
        self.inbox.try_recv().ok()
    }
}

/// The input delay for a line-up: [`delay_for`] the slowest round trip, which is guest to guest through the host
/// (the two slowest guests' round trips to it) with two or more guests. Unmeasured round trips count as 0.
fn delay_of(rtts: &[u32]) -> u32 {
    let mut r = rtts.to_vec();
    r.sort_unstable_by(|a, b| b.cmp(a));
    delay_for(r.iter().take(2).sum())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Phase {
    Connecting,
    Open,
    Started,
    Closed,
}

impl Phase {
    fn c(self) -> i32 {
        match self {
            Phase::Connecting => PBNET_LOBBY_CONNECTING,
            Phase::Open => PBNET_LOBBY_OPEN,
            Phase::Started => PBNET_LOBBY_STARTED,
            Phase::Closed => PBNET_LOBBY_CLOSED,
        }
    }
}

enum Role {
    Host(Host),
    Guest(Guest),
}

/// What the tasks and the menu share.
struct Shared {
    phase: Phase,
    host: bool,
    /// N96: the lobby runs on WebRTC (always in the browser; on the desktop when it hosts for browsers or joined one).
    webrtc: bool,
    role: Option<Role>,
    me: String,
    ticket: String,
    short: String,
    error: String,
    /// Host: each guest connection's outbox by peer name; guest: the host's under [`HOST`].
    peers: BTreeMap<String, mpsc::UnboundedSender<Msg>>,
    /// The same connections' datagram outboxes.
    dgrams: BTreeMap<String, mpsc::UnboundedSender<Vec<u8>>>,
    /// Host: each guest connection's round trip (ms), last read.
    rtts: BTreeMap<String, u32>,
    /// Once the lockstep runs: the line-up ([`Room::peers`]) and its session's inbox.
    lineup: Vec<String>,
    inbox: Option<mpsc::UnboundedSender<(u8, Vec<u8>)>>,
    /// The lockstep of the current match was handed to the starter (cleared by [`Shared::back`]). The line-up and
    /// inbox above outlive it until the next start: the drain of the match that ended, and the host's relay between
    /// guests still finishing it, go on over them.
    lockstep_on: bool,
    /// Host: the first characters of its endpoint ID, for the next match's id.
    id_prefix: String,
    start: Starter,
    gen: u32,
    /// Host: the endpoint whose mDNS record carries the LAN listing (and the runtime to set it on), the listing it
    /// carries now, and the name it gives.
    lan: Option<(Arc<Transport>, Handle)>,
    listed: Option<String>,
    host_name: String,
    // N10 (crate::recover)
    /// The running session's routes.
    routes: Option<Routes>,
    /// Host: the rejoin tokens (issued once) and the epoch; guest: `book.epoch` is the epoch it runs.
    book: Book,
    issued: bool,
    /// Guest: its rejoin token, and the code it dialled.
    token: String,
    code: String,
    /// A reload waits for the game (`go`).
    reload_pending: bool,
    hold: Holder,
    /// A line-up index's silence in the running session (ms; `lockstep_c::quiet_ms` in C).
    quiet: Arc<dyn Fn(u8) -> Option<u64> + Send + Sync>,
    /// N110: a line-up index's player switched away (`lockstep_c::peer_hidden` in C).
    hidden: Arc<dyn Fn(u8) -> bool + Send + Sync>,
    /// Host: the live connection of each peer name (a rejoin from the same endpoint replaces the old one, whose
    /// end must not remove the new one's outboxes).
    conns: BTreeMap<String, u64>,
    next_conn: u64,
    /// N149, host: peers that joined after the start, with their players, waiting for the next resync point to take
    /// the seats the computer stands in for ([`Shared::point`]).
    takers: Vec<(String, Vec<Player>)>,
    /// N149, guest: joined after the start, waiting for that point.
    joining: bool,
    /// Guest: its connection to the host dropped mid-match (it redials), or the host left.
    host_lost: bool,
    host_left: bool,
    /// Host (N11): desync reloads from the last checkpoint so far.
    resync: desync::Resync,
    /// N46: a desync is being mended (the host's or a guest's own mismatch): "Out of sync, going back to the last
    /// save point..." until the next session runs.
    resyncing: bool,
    /// N44: the host holds this many seconds before the next resync (the same point desynced again; a guest learns it
    /// from [`Msg::Held`]), else 0. Until the reload comes.
    held_s: u32,
    /// N46, host: a resync held back by [`desync::Resync::delay`] goes when this passes ([`Shared::resync_poll`]).
    resync_due: Option<std::time::Instant>,
}

impl Shared {
    fn new(host: bool, start: Starter) -> Shared {
        Shared {
            phase: Phase::Connecting,
            host,
            webrtc: cfg!(not(feature = "iroh")),
            role: None,
            me: String::new(),
            ticket: String::new(),
            short: String::new(),
            error: String::new(),
            peers: BTreeMap::new(),
            dgrams: BTreeMap::new(),
            rtts: BTreeMap::new(),
            lineup: Vec::new(),
            inbox: None,
            lockstep_on: false,
            id_prefix: String::new(),
            start,
            gen: 0,
            lan: None,
            listed: None,
            host_name: String::new(),
            routes: None,
            book: Book::default(),
            issued: false,
            token: String::new(),
            code: String::new(),
            reload_pending: false,
            hold: Arc::new(|| {}),
            quiet: Arc::new(|_| None),
            hidden: Arc::new(|_| false),
            conns: BTreeMap::new(),
            next_conn: 0,
            takers: Vec::new(),
            joining: false,
            host_lost: false,
            host_left: false,
            resync: desync::Resync::default(),
            resyncing: false,
            held_s: 0,
            resync_due: None,
        }
    }

    fn bump(&mut self) {
        self.gen = self.gen.wrapping_add(1);
        self.relist();
    }

    /// Host: the LAN listing for the room as it is now (None unless open, or N149 started with a seat the computer
    /// stands in for that nobody is about to take).
    fn listing(&self) -> Option<String> {
        let Some(Role::Host(h)) = &self.role else { return None };
        let room = h.room();
        // N149: a continue lobby's seats the computer plays are open too
        let open = match self.phase {
            Phase::Open => room.open(),
            Phase::Started if room.started => room.stand_ins().len().saturating_sub(self.takers.len()),
            _ => 0,
        };
        if self.phase == Phase::Started && open == 0 {
            return None;
        }
        Listing { id: room.id.clone(), name: self.host_name.clone(), open: open as u8 }.fit()
    }

    /// Host: puts the listing in the mDNS record when it changed (none once started or closed).
    fn relist(&mut self) {
        let Some((t, rt)) = &self.lan else { return };
        let l = self.listing();
        if l != self.listed {
            // the endpoint republishes on its runtime; the menu's commands come from the caller's thread
            let _g = rt.enter();
            if let Err(e) = t.set_lan_listing(l.as_deref()) {
                eprintln!("pbnet: LAN listing: {e}");
            }
            self.listed = l;
        }
    }

    fn close(&mut self, why: &str) {
        if self.phase != Phase::Closed {
            self.phase = Phase::Closed;
            self.error = why.into();
            self.bump();
        }
    }

    fn host(&mut self) -> Option<&mut Host> {
        match &mut self.role {
            Some(Role::Host(h)) => Some(h),
            _ => None,
        }
    }

    /// Sends the host's messages to their peers.
    fn dispatch(&mut self, out: Vec<(To, Msg)>) {
        let Some(Role::Host(h)) = &self.role else { return };
        let guests: Vec<String> = h.room().peers().into_iter().skip(1).collect();
        for (to, m) in out {
            if matches!(m, Msg::Start(_)) {
                self.phase = Phase::Started;
            }
            let names = match to {
                To::Peer(p) => vec![p],
                To::All => guests.clone(),
            };
            for n in names {
                if let Some(tx) = self.peers.get(&n) {
                    let _ = tx.send(m.clone());
                }
            }
        }
        self.bump();
    }

    /// A host command: applied, sent, 1; or 0 when this isn't an open host lobby.
    fn host_cmd(&mut self, f: impl FnOnce(&mut Host) -> Vec<(To, Msg)>) -> bool {
        if self.phase != Phase::Open {
            return false;
        }
        let Some(h) = self.host() else { return false };
        let out = f(h);
        self.dispatch(out);
        true
    }

    /// A guest's message to the host: 1 if queued.
    fn send_host(&mut self, m: Msg) -> bool {
        match self.peers.get(HOST) {
            Some(tx) if self.phase == Phase::Open => tx.send(m).is_ok(),
            _ => false,
        }
    }

    /// Host: the input delay for the room's guests' round trips.
    fn delay(&self) -> u32 {
        let Some(Role::Host(h)) = &self.role else { return delay_for(0) };
        let rtts: Vec<u32> = h.room().peers().iter().skip(1).map(|p| self.rtts.get(p).copied().unwrap_or(0)).collect();
        delay_of(&rtts)
    }

    /// The match started: the lockstep on the started room's line-up, handed to the starter. Once.
    fn lockstep(&mut self) {
        if self.lockstep_on {
            return;
        }
        let room = match &self.role {
            Some(Role::Host(h)) => h.room().clone(),
            Some(Role::Guest(Guest { room: Some(r), .. })) => r.clone(),
            _ => return,
        };
        let lineup = room.peers();
        let Some(me) = lineup.iter().position(|p| *p == self.me) else { return };
        let mut seats = [NO_PEER; SEATS];
        for (i, s) in room.seats.iter().enumerate() {
            if let Some(s) = s.as_ref().filter(|s| s.peer != CPU) {
                seats[i] = lineup.iter().position(|p| *p == s.peer).map_or(NO_PEER, |p| p as u8);
            }
        }
        let out = if self.host {
            lineup.iter().map(|p| if p == HOST { None } else { self.dgrams.get(p).cloned() }).collect()
        } else {
            vec![self.dgrams.get(HOST).cloned()]
        };
        let out: Routes = Arc::new(Mutex::new(out));
        let (tx, inbox) = mpsc::unbounded_channel();
        let cfg = Config { me: me as u8, peers: lineup.len() as u8, seats, delay: room.delay.clamp(2, 15) };
        self.lineup = lineup;
        self.inbox = Some(tx);
        self.routes = Some(out.clone());
        if self.host && !self.issued {
            // N10: every guest's rejoin token, to it alone
            self.issued = true;
            for (peer, t) in self.book.issue(&room) {
                if let Some(tx) = self.peers.get(&peer) {
                    let _ = tx.send(Msg::Token(t));
                }
            }
        }
        self.lockstep_on = true;
        (self.start)(cfg, Wire { out, host: self.host, inbox, epoch: self.book.epoch });
    }

    // ------------------------------------------------ N10: recovery

    /// The started room (host's or guest's).
    fn room(&self) -> Option<&Room> {
        match &self.role {
            Some(Role::Host(h)) => Some(h.room()),
            Some(Role::Guest(g)) => g.room.as_ref(),
            None => None,
        }
    }

    /// Epoch `epoch` of `room` is to be played: the lockstep holds until the game took it ([`Shared::go`]).
    fn begin_reload(&mut self, room: Room, epoch: u32) {
        match &mut self.role {
            Some(Role::Host(h)) => *h.room_mut() = room,
            Some(Role::Guest(g)) => g.room = Some(room),
            None => return,
        }
        self.book.epoch = epoch;
        self.phase = Phase::Started;
        self.held_s = 0;
        self.inbox = None;
        self.routes = None;
        self.lockstep_on = false;
        self.reload_pending = true;
        (self.hold)();
        self.bump();
    }

    /// The game set up the current epoch's room: its lockstep starts. False if `epoch` is not the current one.
    fn go(&mut self, epoch: u32) -> bool {
        if !self.reload_pending {
            return true;
        }
        if epoch != self.book.epoch {
            return false;
        }
        self.reload_pending = false;
        self.resyncing = false;
        self.lockstep();
        self.bump();
        true
    }

    /// Host: every peer reloads the last checkpoint with the room as it is now, on the next epoch.
    fn host_reload(&mut self) {
        let Some(Role::Host(h)) = &self.role else { return };
        let room = recover::reload_room(h.room(), recover::last_checkpoint(&h.room().id));
        let epoch = self.book.epoch + 1;
        // every connected guest: also one the computer now stands in for, which (still there after all) asks for
        // its seats back at once
        for tx in self.peers.values() {
            let _ = tx.send(Msg::Reload { room: room.clone(), epoch });
        }
        eprintln!("pbnet: reload {epoch} from {}", if room.checkpoint.is_some() { "the last checkpoint" } else { "the match start" });
        self.begin_reload(room, epoch);
    }

    /// N11, N46: the running session's hashes differ from a peer's. The host has every peer reload the last resync
    /// point, unless a reload is under way; one more from the same point holds the game first
    /// ([`desync::Resync::delay`], fired by [`Shared::resync_poll`]). A guest only shows the resync and waits for the
    /// host's reload. Whether a reload was asked now.
    fn desync(&mut self) -> bool {
        if self.phase != Phase::Started || self.reload_pending || self.inbox.is_none() || self.resync_due.is_some() {
            return false;
        }
        if !self.resyncing {
            self.resyncing = true;
            self.bump();
        }
        let Some(Role::Host(h)) = &self.role else { return false };
        let room = recover::reload_room(h.room(), recover::last_checkpoint(&h.room().id));
        let wait = self.resync.delay(room.checkpoint.as_ref());
        if !wait.is_zero() {
            eprintln!("pbnet: desync again from the same point: the game holds {} s, then everyone resyncs", wait.as_secs());
            (self.hold)();
            self.resync_due = Some(std::time::Instant::now() + wait);
            // N44: every player is told the last save point did not mend it, and how long the game holds
            self.held_s = wait.as_secs().max(1) as u32;
            for tx in self.peers.values() {
                let _ = tx.send(Msg::Held { secs: self.held_s });
            }
            self.bump();
            return false;
        }
        eprintln!("pbnet: desync at epoch {}: everyone resyncs", self.book.epoch);
        self.host_reload();
        true
    }

    /// N46, host: a held-back resync whose wait is over goes now. Whether it went.
    fn resync_poll(&mut self) -> bool {
        let Some(at) = self.resync_due else { return false };
        if std::time::Instant::now() < at {
            return false;
        }
        self.resync_due = None;
        if self.phase != Phase::Started || self.reload_pending {
            return false;
        }
        eprintln!("pbnet: desync at epoch {}: everyone resyncs", self.book.epoch);
        self.host_reload();
        true
    }

    /// Host: `peer` (a connection's name) is back with `token`.
    fn rejoin(&mut self, peer: &str, token: &str, intact: bool, epoch: u32) {
        let reply = |s: &Self, m: Msg| {
            if let Some(tx) = s.peers.get(peer) {
                let _ = tx.send(m);
            }
        };
        if self.phase != Phase::Started {
            return reply(self, Msg::Refused("the match has not started".into()));
        }
        let mut lineup = self.lineup.clone();
        let Some(Role::Host(h)) = &mut self.role else { return };
        let out = self.book.rejoin(h.room_mut(), &mut lineup, token, peer, intact, epoch);
        eprintln!("pbnet: rejoin of {peer}: {out:?}");
        match out {
            Outcome::Resume { index } => {
                if !self.reload_pending {
                    self.lineup = lineup;
                    if let Some(r) = &self.routes {
                        let tx = self.dgrams.get(peer).cloned();
                        if let Some(slot) = r.lock().unwrap_or_else(|e| e.into_inner()).get_mut(index) {
                            *slot = tx;
                        }
                    }
                    reply(self, Msg::Resumed);
                } else {
                    // the host itself is setting up a reload: the rejoiner takes that one
                    let room = h.room().clone();
                    reply(self, Msg::Reload { room, epoch: self.book.epoch });
                }
            }
            Outcome::Join => {
                self.lineup = lineup;
                let room = h.room().clone();
                reply(self, Msg::Reload { room, epoch: self.book.epoch });
            }
            Outcome::Reload => self.host_reload(),
            Outcome::Refused(why) => reply(self, Msg::Refused(why)),
        }
        self.bump();
    }

    /// N149, host: `peer`'s Hello came after the start. With a seat the computer stands in for, it waits for the next
    /// resync point ([`Msg::Joining`]); else it is refused.
    fn hello_started(&mut self, peer: &str, ident: &Ident, players: Vec<Player>) {
        let pending = self.takers.iter().filter(|(p, _)| p != peer).map(|(_, pl)| pl.len()).sum();
        let Some(Role::Host(h)) = &self.role else { return };
        let m = match h.can_take_over(ident, &players, pending) {
            Ok(()) => {
                eprintln!("pbnet: {peer} joined the match: it takes a seat at the next resync point");
                self.takers.retain(|(p, _)| p != peer);
                self.takers.push((peer.to_string(), players));
                Msg::Joining
            }
            Err(why) => Msg::Refused(why),
        };
        if let Some(tx) = self.peers.get(peer) {
            let _ = tx.send(m);
        }
        self.bump();
    }

    /// N149, host: a resync point was taken (the start of a turn or of a minigame). Peers waiting for it take their
    /// seats and every peer reloads that point, so the seats' players change on the same frame everywhere. Whether a
    /// reload went.
    fn point(&mut self) -> bool {
        if !self.host || self.phase != Phase::Started || self.reload_pending || self.takers.is_empty() {
            return false;
        }
        let takers = std::mem::take(&mut self.takers);
        let Some(Role::Host(h)) = &mut self.role else { return false };
        let mut any = false;
        for (peer, players) in takers {
            if !self.peers.contains_key(&peer) {
                continue;
            }
            let m = match h.take_over(&peer, &players) {
                Ok(seats) => {
                    eprintln!("pbnet: {peer} takes seats {seats:?} from the computer");
                    any = true;
                    self.book.issue_to(h.room(), &peer).map(Msg::Token)
                }
                Err(why) => Some(Msg::Refused(why)),
            };
            if let (Some(m), Some(tx)) = (m, self.peers.get(&peer)) {
                let _ = tx.send(m);
            }
        }
        if any {
            self.host_reload();
        } else {
            self.bump();
        }
        any
    }

    /// Host: the computer plays the seats of line-up index `index`; everyone reloads.
    fn stand_in(&mut self, index: usize) -> bool {
        if !self.host || self.phase != Phase::Started || index == 0 {
            return false;
        }
        let Some(peer) = self.lineup.get(index).cloned() else { return false };
        let Some(Role::Host(h)) = &mut self.role else { return false };
        if !recover::stand_in(h.room_mut(), &peer) {
            return false;
        }
        eprintln!("pbnet: the computer plays {peer}'s seats");
        self.host_reload();
        true
    }

    fn status(&self) -> Status {
        let running = self.phase == Phase::Started && self.room().is_some_and(|r| r.started);
        let mut st = Status {
            running,
            host: self.host,
            epoch: self.book.epoch,
            reconnecting: self.host_lost && !self.host_left,
            host_left: self.host_left || self.host_lost,
            reloading: self.reload_pending,
            ..Status::default()
        };
        if self.resyncing && self.room().is_some() {
            st.resync = if self.held_s > 0 { desync::held_text(self.held_s) } else { desync::RESYNC_TEXT.into() };
            st.held_s = self.held_s;
        }
        st.resyncs = self.resync.done;
        if let (true, Some(room)) = (running, self.room()) {
            if self.inbox.is_some() {
                st.waiting =
                    recover::waiting_or_hidden(room, &self.lineup, &self.me, |p| (self.quiet)(p), |p| (self.hidden)(p));
            }
        }
        if st.host_left {
            st.message = recover::HOST_LEFT.into();
        } else if let Some(w) = st.waiting.first() {
            st.message = if w.hidden {
                format!("Waiting for {}: their game is in the background", w.name)
            } else {
                format!("Waiting for {}", w.name)
            };
        }
        st
    }

    /// Guest: the rejoin record for the match it plays (once it has a token).
    fn keep_record(&self) {
        let (Some(dir), Some(room)) = (recover::user_dir(), self.room()) else { return };
        if self.host || self.token.is_empty() || self.code.is_empty() {
            return;
        }
        recover::save_record(&dir, &Rejoin { code: self.code.clone(), id: room.id.clone(), token: self.token.clone(), at: 0 });
    }

    /// This machine's match is over: the lobby is open again with the same people. The host reopens the room for
    /// everyone as a new match id (a guest whose connection is gone loses its seats); a guest goes back to the room the
    /// host sent after the match, or will send, and is closed if its connection to the host is gone. False unless
    /// started.
    fn back(&mut self) -> bool {
        if self.phase != Phase::Started {
            return false;
        }
        self.lockstep_on = false;
        if self.host {
            let secs = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap_or_default().as_secs();
            let id = format!("{}-{secs}", self.id_prefix);
            let connected: Vec<String> = self.peers.keys().cloned().collect();
            let Some(h) = self.host() else { return false };
            let mut out = h.reopen(id);
            for p in h.room().peers().into_iter().skip(1) {
                if !connected.contains(&p) {
                    out.extend(h.gone(&p));
                }
            }
            self.phase = Phase::Open;
            self.dispatch(out);
            return true;
        }
        if let Some(Role::Guest(g)) = &mut self.role {
            g.back();
        }
        // N39: a finished match is never offered to rejoin (under the lock, so the keep tick can't write it again)
        if let Some(dir) = recover::user_dir() {
            recover::forget(&dir);
        }
        if self.peers.contains_key(HOST) {
            self.phase = Phase::Open;
            self.bump();
        } else {
            self.close("Lost the connection to the host.");
        }
        true
    }

    /// A lockstep datagram from the connection to `peer`: delivered here, or (host) relayed to the guest it is for.
    fn datagram_in(&self, peer: &str, d: &[u8]) {
        let (Some(inbox), Some((name, data))) = (&self.inbox, undatagram(d)) else { return };
        let Ok(idx) = name.parse::<usize>() else { return };
        let epoch = self.book.epoch;
        if !self.host {
            // from the host: the name is the sender's
            if let (true, Some(data)) = (self.lineup.get(idx).is_some_and(|p| *p != self.me), recover::untag(epoch, data)) {
                let _ = inbox.send((idx as u8, data.to_vec()));
            }
            return;
        }
        // from a guest: the name is the receiver's
        let Some(from) = self.lineup.iter().position(|p| p == peer) else { return };
        if idx == 0 {
            if let Some(data) = recover::untag(epoch, data) {
                let _ = inbox.send((from as u8, data.to_vec()));
            }
        } else if idx != from {
            // relayed as it came (with its epoch: the receiver drops another session's)
            if let Some(tx) = self.lineup.get(idx).and_then(|p| self.dgrams.get(p)) {
                let _ = tx.send(datagram(&from.to_string(), data));
            }
        }
    }

    fn snapshot(&self) -> Snapshot {
        let (room, seats) = match &self.role {
            Some(Role::Host(h)) => (Some(h.room().clone()), h.room().seats_of(HOST)),
            Some(Role::Guest(g)) => (g.room.clone(), g.seats()),
            None => (None, vec![]),
        };
        Snapshot {
            state: self.phase,
            host: self.host,
            me: self.me.clone(),
            code: self.ticket.clone(),
            short: self.short.clone(),
            error: self.error.clone(),
            seats,
            room,
            gen: self.gen,
            answer: crate::link::answer_code(),
            webrtc: self.webrtc,
            joining: self.joining,
        }
    }
}

type Sh = Arc<Mutex<Shared>>;

fn lock(s: &Sh) -> std::sync::MutexGuard<'_, Shared> {
    s.lock().unwrap_or_else(|e| e.into_inner())
}

/// The lobby as the menu sees it (`pbnet_lobby_json`).
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Snapshot {
    pub state: Phase,
    /// This machine hosts.
    pub host: bool,
    /// This machine's peer name in the room ([`HOST`] for the host, else its endpoint ID).
    pub me: String,
    /// Host: its whole ticket (a join code that needs no DHT lookup); empty until the endpoint is up.
    pub code: String,
    /// Host: its short code once it is online; empty before (or if it couldn't be put online).
    pub short: String,
    /// Why the lobby closed, or why the short code isn't online.
    pub error: String,
    /// This machine's seats, in seat order.
    pub seats: Vec<usize>,
    /// The room as the host last sent it (None before a guest is seated).
    pub room: Option<Room>,
    /// Changes on every change above.
    pub gen: u32,
    /// N92, a browser guest while it connects: its answer for the host to paste (`pbnet_lobby_answer`).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub answer: String,
    /// N96: the lobby runs on WebRTC: its codes are offers and a joining guest's answer goes back to the host.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub webrtc: bool,
    /// N149, guest: joined after the start; it takes a seat at the next resync point.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub joining: bool,
}

/// What hosting or joining needs, as the menu passes it (`pbnet_lobby_host` / `pbnet_lobby_join` JSON).
#[derive(Clone, Debug, Deserialize)]
pub struct Setup {
    pub build: String,
    pub disc: String,
    pub players: Vec<Player>,
    /// `n0`, `own` (with `relay_url`) or `off`, as [`Relay::parse`].
    #[serde(default)]
    pub relay: String,
    #[serde(default)]
    pub relay_url: String,
    /// The host's match id (default: from its endpoint ID and the time).
    #[serde(default)]
    pub id: Option<String>,
    /// The host puts a short code online (default on; tests without internet turn it off).
    #[serde(default = "yes")]
    pub short: bool,
    /// Host: continue the online save at this path (`pbnet_save_list`'s `path`): its room and checkpoint (N9).
    #[serde(default)]
    pub resume: Option<String>,
    /// N96, desktop host: the lobby is for browsers (WebRTC offer codes, guests' answers pasted back) instead of iroh.
    #[serde(default)]
    pub webrtc: bool,
}

fn yes() -> bool {
    true
}

impl Setup {
    fn ident(&self) -> Ident {
        Ident { build: self.build.clone(), disc: self.disc.clone() }
    }
}

/// A running lobby: the shared state and the main task's quit switch.
pub struct Lobby {
    shared: Sh,
    quit: Option<oneshot::Sender<()>>,
}

impl Lobby {
    /// Hosts a lobby on the endpoint `bind` makes, its tasks on `rt`; its lockstep goes to `start`.
    pub fn host<B>(rt: &Handle, bind: B, setup: Setup, start: Starter) -> Lobby
    where
        B: Future<Output = Result<Transport, String>> + Send + 'static,
    {
        let shared: Sh = Arc::new(Mutex::new(Shared::new(true, start)));
        let (quit, q) = oneshot::channel();
        rt.spawn(run_host(bind, shared.clone(), setup, q));
        Lobby { shared, quit: Some(quit) }
    }

    /// Joins the lobby at `code` (a short code, ticket, bare endpoint ID or a link with one) from the endpoint
    /// `bind` makes; its lockstep goes to `start`.
    pub fn join<B>(rt: &Handle, bind: B, setup: Setup, code: &str, start: Starter) -> Lobby
    where
        B: Future<Output = Result<Transport, String>> + Send + 'static,
    {
        let shared: Sh = Arc::new(Mutex::new(Shared::new(false, start)));
        let (quit, q) = oneshot::channel();
        // N96: or a browser host's offer (a desktop joins it over WebRTC)
        let code = codes::code_in(code).or_else(|| crate::rtc::codes::code_in(code)).unwrap_or_else(|| code.trim().to_string());
        rt.spawn(run_guest(bind, shared.clone(), setup, code, q));
        Lobby { shared, quit: Some(quit) }
    }

    pub fn snapshot(&self) -> Snapshot {
        lock(&self.shared).snapshot()
    }

    /// N96: says the lobby is a WebRTC one before its transport is bound (the menu lays itself out by it).
    fn webrtc(self, on: bool) -> Lobby {
        lock(&self.shared).webrtc |= on;
        self
    }

    /// Characters and teams for this machine's seats, in seat order. False if not open.
    pub fn picks(&self, picks: Vec<Pick>) -> bool {
        let mut s = lock(&self.shared);
        if s.host {
            s.host_cmd(|h| h.picks(&picks))
        } else {
            s.send_host(Msg::Picks(picks))
        }
    }

    /// Guest: ready (or not) for the line-up last seen. False for the host (always ready) or before seated.
    pub fn ready(&self, ready: bool) -> bool {
        let mut s = lock(&self.shared);
        let m = match &s.role {
            Some(Role::Guest(g)) => g.ready(ready),
            _ => None,
        };
        m.is_some_and(|m| s.send_host(m))
    }

    /// Host: the rules (clamped by [`Host::settings`]).
    pub fn settings(&self, board: u8, turns: u8, bonus: bool, teams: bool, handicaps: [u8; SEATS]) -> bool {
        lock(&self.shared).host_cmd(|h| h.settings(board, turns, bonus, teams, handicaps))
    }

    /// Host: the computer in seat `i` at `difficulty`, or the seat open again (None).
    pub fn cpu(&self, i: usize, difficulty: Option<u8>) -> bool {
        lock(&self.shared).host_cmd(|h| h.cpu(i, difficulty))
    }

    /// N149, continue lobby: this machine's player in seat `from` takes seat `to`, one the computer plays. False if
    /// not open.
    pub fn take(&self, from: usize, to: usize) -> bool {
        let mut s = lock(&self.shared);
        if s.host {
            s.host_cmd(|h| h.take_seat(from, to))
        } else {
            s.send_host(Msg::Take { from, to })
        }
    }

    /// N149, host: a resync point was taken ([`Shared::point`]).
    pub fn point(&self) -> bool {
        lock(&self.shared).point()
    }

    /// Host: starts the match with `seed` (0: one from the clock), and its lockstep. Err: why not.
    pub fn start(&self, seed: u64) -> Result<(), String> {
        let seed = if seed == 0 { clock_seed() } else { seed };
        let mut s = lock(&self.shared);
        if s.phase != Phase::Open {
            return Err("the lobby isn't open".into());
        }
        let delay = s.delay();
        let out = s.host().ok_or("only the host starts")?.start_with(seed, delay)?;
        s.dispatch(out);
        s.lockstep();
        Ok(())
    }

    /// This lobby started a lockstep (it reached the start) and its match is not over.
    pub fn lockstep_started(&self) -> bool {
        let s = lock(&self.shared);
        s.lockstep_on || s.reload_pending
    }

    /// Rejoins the match of the rejoin record `r` from a new process (N10): dials its code from the endpoint `bind`
    /// makes and asks the host for a reload; the lockstep of the reloaded room goes to `start`.
    pub fn rejoin<B>(rt: &Handle, bind: B, setup: Setup, r: Rejoin, start: Starter) -> Lobby
    where
        B: Future<Output = Result<Transport, String>> + Send + 'static,
    {
        let shared: Sh = Arc::new(Mutex::new(Shared::new(false, start)));
        let (quit, q) = oneshot::channel();
        {
            let mut s = lock(&shared);
            s.token = r.token.clone();
            s.code = r.code.clone();
        }
        rt.spawn(run_guest(bind, shared.clone(), setup, r.code, q));
        Lobby { shared, quit: Some(quit) }
    }

    /// N10: how the lobby holds the game's lockstep during a reload, and reads a peer's silence.
    pub fn set_hooks(&self, hold: Holder, quiet: Arc<dyn Fn(u8) -> Option<u64> + Send + Sync>) {
        let mut s = lock(&self.shared);
        s.hold = hold;
        s.quiet = quiet;
    }

    /// N110: who switched away (a line-up index's player), for the match's waiting list.
    pub fn set_hidden_hook(&self, hidden: Arc<dyn Fn(u8) -> bool + Send + Sync>) {
        lock(&self.shared).hidden = hidden;
    }

    /// N10: the match's recovery as its UI shows it.
    pub fn status(&self) -> Status {
        lock(&self.shared).status()
    }

    /// N10: the started match's epoch (one more per reload).
    pub fn epoch(&self) -> u32 {
        lock(&self.shared).book.epoch
    }

    /// N10: the game took epoch `epoch`'s room: its lockstep starts (true also when nothing was held).
    pub fn go(&self, epoch: u32) -> bool {
        lock(&self.shared).go(epoch)
    }

    /// N10, host: the computer plays line-up index `index`'s seats; every peer reloads the last checkpoint.
    pub fn stand_in(&self, index: usize) -> bool {
        lock(&self.shared).stand_in(index)
    }

    /// This machine's match is over: back in the open lobby ([`Shared::back`]). False unless started.
    pub fn back(&self) -> bool {
        lock(&self.shared).back()
    }

    /// N11, host: a desync in the running session; every peer reloads the last checkpoint. Whether it reloads (a
    /// guest never does: the host sees every mismatch too).
    pub fn desync(&self) -> bool {
        lock(&self.shared).desync()
    }

    /// N46, host: a resync held back by its wait goes once the wait is over. Whether it went.
    pub fn resync_poll(&self) -> bool {
        lock(&self.shared).resync_poll()
    }

    /// Leaves: the host closes the lobby for everyone, a guest frees its seats. The tasks wind down on their own.
    pub fn leave(mut self) {
        if let Some(q) = self.quit.take() {
            let _ = q.send(());
        }
    }
}

impl Drop for Lobby {
    fn drop(&mut self) {
        if let Some(q) = self.quit.take() {
            let _ = q.send(());
        }
    }
}

fn clock_seed() -> u64 {
    let t = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap_or_default();
    (t.as_nanos() as u64) | 1
}

// ---------------------------------------------------------------- host

async fn run_host<B: Future<Output = Result<Transport, String>>>(bind: B, sh: Sh, setup: Setup, mut quit: oneshot::Receiver<()>) {
    let t = match bind.await {
        Ok(t) => Arc::new(t),
        Err(e) => return lock(&sh).close(&format!("Couldn't go online: {e}")),
    };
    lock(&sh).webrtc = t.is_rtc();
    t.ready().await;
    let id = setup.id.clone().unwrap_or_else(|| {
        let secs = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap_or_default().as_secs();
        format!("{}-{secs}", &t.id().to_string()[..8])
    });
    let host = match &setup.resume {
        None => Ok(Host::new(id, setup.ident(), &setup.players)),
        Some(path) => crate::save::Save::read(std::path::Path::new(path))
            .and_then(|sv| Host::resume(&sv.room, sv.checkpoint(), setup.ident(), &setup.players)),
    };
    let host = match host {
        Ok(h) => h,
        Err(e) => {
            lock(&sh).close(&format!("Couldn't continue the save: {e}"));
            return t.close().await;
        }
    };
    {
        let mut s = lock(&sh);
        s.role = Some(Role::Host(host));
        s.me = HOST.into();
        s.host_name = setup.players.first().map(|p| p.name.clone()).unwrap_or_default();
        s.lan = Some((t.clone(), Handle::current()));
        s.id_prefix = t.id().to_string()[..8].to_string();
        s.ticket = t.ticket();
        s.phase = Phase::Open;
        s.bump();
    }
    if setup.short {
        tokio::spawn(keep_code(t.clone(), Arc::downgrade(&sh)));
    }
    loop {
        tokio::select! {
            p = t.accept::<Msg>() => match p {
                Some(p) => drop(tokio::spawn(guest_conn(p, sh.clone()))),
                None => break,
            },
            _ = &mut quit => break,
        }
    }
    let leaving = {
        let mut s = lock(&sh);
        // after the start too: the guests show that the host saved and quit (N10)
        for tx in s.peers.values() {
            let _ = tx.send(Msg::Leave);
        }
        s.close("You closed the lobby.");
        !s.peers.is_empty()
    };
    if leaving {
        tokio::time::sleep(LEAVE_LINGER).await;
    }
    t.close().await;
}

/// The short code: rolled, then republished while the lobby is open (until the [`Lobby`] is gone).
async fn keep_code(t: Arc<Transport>, sh: std::sync::Weak<Mutex<Shared>>) {
    let mut code = None;
    loop {
        let r = t.publish_code(code.clone()).await;
        {
            let Some(sh) = sh.upgrade() else { return };
            let mut s = lock(&sh);
            if s.phase == Phase::Closed {
                return;
            }
            match r {
                Ok(c) => {
                    if s.short != c {
                        s.short = c.clone();
                        s.bump();
                    }
                    // N139: a WebRTC host's long code is its offer now (the fallback to a short code's)
                    if t.is_rtc() && s.ticket != t.ticket() {
                        s.ticket = t.ticket();
                        s.bump();
                    }
                    code = Some(c);
                }
                // N92: no offer could be made (no WebRTC, no network)
                Err(e) if t.is_rtc() => {
                    s.error = e;
                    s.bump();
                }
                // the ticket still joins; the next round tries again
                Err(e) => {
                    s.error = format!("The short code isn't online ({e}); share the long code instead.");
                    s.bump();
                }
            }
            // N92: a pasted answer that didn't connect (the code shown is the next guest's), or "" once one did
            if let Some(e) = t.take_error() {
                if s.error != e {
                    s.error = e;
                    s.bump();
                }
            }
        }
        tokio::time::sleep(if code.is_some() { t.republish() } else { Duration::from_secs(10) }).await;
    }
}

/// One joiner's connection on the host: its messages into the `Host`, the `Host`'s to it; gone when it ends.
async fn guest_conn(mut p: Peer<Msg>, sh: Sh) {
    let peer = p.id().to_string();
    let (tx, mut outbox) = mpsc::unbounded_channel();
    let (dtx, mut dgrams) = mpsc::unbounded_channel::<Vec<u8>>();
    let conn = {
        let mut s = lock(&sh);
        if s.phase == Phase::Closed {
            p.close("closed");
            return;
        }
        s.peers.insert(peer.clone(), tx);
        s.dgrams.insert(peer.clone(), dtx);
        s.next_conn += 1;
        let conn = s.next_conn;
        s.conns.insert(peer.clone(), conn);
        conn
    };
    let mut refused = None;
    let mut rtt = tokio::time::interval(RTT_EVERY);
    loop {
        tokio::select! {
            Some(d) = dgrams.recv() => p.send_datagram(d),
            _ = rtt.tick() => {
                if let Some(r) = p.rtt() {
                    lock(&sh).rtts.insert(peer.clone(), r.as_millis().min(u32::MAX as u128) as u32);
                }
            }
            m = p.recv_any() => match m {
                Incoming::Datagram(d) => lock(&sh).datagram_in(&peer, &d),
                Incoming::Msg(Ok(Msg::Rejoin { token, intact, epoch })) => lock(&sh).rejoin(&peer, &token, intact, epoch),
                Incoming::Msg(Ok(Msg::Hello { ident, players })) if lock(&sh).phase == Phase::Started => {
                    lock(&sh).hello_started(&peer, &ident, players)
                }
                Incoming::Msg(Ok(m)) => {
                    let mut s = lock(&sh);
                    let Some(h) = s.host() else { break };
                    let out = h.on(&peer, m);
                    s.dispatch(out);
                }
                Incoming::Msg(Err(_)) => break,
            },
            Some(m) = outbox.recv() => {
                if matches!(m, Msg::Refused(_)) {
                    refused = Some(tokio::time::Instant::now() + REFUSED_LINGER);
                }
                p.send(m);
            }
            _ = tokio::time::sleep_until(refused.unwrap_or_else(tokio::time::Instant::now)), if refused.is_some() => break,
        }
    }
    p.close("bye");
    let mut s = lock(&sh);
    if s.conns.get(&peer) != Some(&conn) {
        // a rejoin from the same endpoint has replaced this connection: its outboxes are the new one's
        return;
    }
    s.conns.remove(&peer);
    s.takers.retain(|(p, _)| *p != peer);
    s.peers.remove(&peer);
    s.dgrams.remove(&peer);
    s.rtts.remove(&peer);
    if let Some(h) = s.host() {
        let out = h.gone(&peer);
        if !out.is_empty() {
            s.dispatch(out);
        }
    }
}

// ---------------------------------------------------------------- guest

async fn run_guest<B: Future<Output = Result<Transport, String>>>(bind: B, sh: Sh, setup: Setup, code: String, mut quit: oneshot::Receiver<()>) {
    let t = match bind.await {
        Ok(t) => t,
        Err(e) => return lock(&sh).close(&format!("Couldn't go online: {e}")),
    };
    lock(&sh).webrtc = t.is_rtc();
    let me = t.id().to_string();
    {
        let mut s = lock(&sh);
        s.role = Some(Role::Guest(Guest::new(me.clone())));
        s.me = me;
        if s.code.is_empty() {
            s.code = code.clone();
        }
        s.bump();
    }
    // N10: a rejoin from a new process (it has a token and no match yet) asks for a reload at once
    let mut first = true;
    let mut kept = 0u64;
    // one connection per round: after the start a dropped one is dialled again until the host is back or left
    'conn: loop {
        let mut p = tokio::select! {
            r = t.dial::<Msg>(&code) => match r {
                Ok(p) => p,
                Err(e) => {
                    let held = {
                        let mut s = lock(&sh);
                        let held = s.phase == Phase::Started || !s.token.is_empty();
                        if held {
                            s.host_lost = true;
                            s.bump();
                        } else {
                            s.close(&e);
                        }
                        held
                    };
                    if held {
                        // N10: the match holds; dial again
                        tokio::select! {
                            _ = tokio::time::sleep(REDIAL_EVERY) => continue 'conn,
                            _ = &mut quit => {
                                lock(&sh).close("You left.");
                                break 'conn;
                            }
                        }
                    }
                    return t.close().await;
                }
            },
            _ = &mut quit => {
                lock(&sh).close("You left.");
                return t.close().await;
            }
        };
        let (tx, mut outbox) = mpsc::unbounded_channel();
        let (dtx, mut dgrams) = mpsc::unbounded_channel::<Vec<u8>>();
        {
            let mut s = lock(&sh);
            s.peers.insert(HOST.into(), tx);
            s.dgrams.insert(HOST.into(), dtx.clone());
            if let Some(r) = &s.routes {
                // N10: the running session's datagrams go out on this connection
                r.lock().unwrap_or_else(|e| e.into_inner())[0] = Some(dtx);
            }
            if first && s.token.is_empty() {
                p.send(Guest::hello(setup.ident(), setup.players.clone()));
            } else {
                let intact = s.inbox.is_some() || s.reload_pending;
                p.send(Msg::Rejoin { token: s.token.clone(), intact, epoch: s.book.epoch });
            }
            first = false;
        }
        let mut keep = tokio::time::interval(Duration::from_secs(recover::KEEP));
        loop {
            tokio::select! {
                Some(d) = dgrams.recv() => p.send_datagram(d),
                _ = keep.tick() => {
                    // the lock is held while it writes: a match over (Shared::back forgets the record) stays over
                    let s = lock(&sh);
                    if let (Some(dir), true) = (recover::user_dir(), s.phase == Phase::Started) {
                        recover::keep(&dir, &mut kept);
                    }
                }
                m = p.recv_any() => {
                    let m = match m {
                        Incoming::Datagram(d) => {
                            lock(&sh).datagram_in(HOST, &d);
                            continue;
                        }
                        Incoming::Msg(m) => m,
                    };
                    let mut s = lock(&sh);
                    let started = s.phase == Phase::Started;
                    let rejoining = !s.token.is_empty();
                    // N10's messages, and the host leaving mid-match
                    let m = match m {
                        Ok(Msg::Token(tok)) => {
                            s.token = tok;
                            s.keep_record();
                            continue;
                        }
                        Ok(Msg::Resumed) => {
                            s.host_lost = false;
                            s.bump();
                            continue;
                        }
                        Ok(Msg::Held { secs }) => {
                            // N44: the host holds before the next resync; until its reload comes
                            if started && !s.reload_pending {
                                s.resyncing = true;
                                s.held_s = secs.max(1);
                                s.bump();
                            }
                            continue;
                        }
                        Ok(Msg::Reload { room, epoch }) => {
                            s.host_lost = false;
                            s.joining = false;
                            eprintln!("pbnet: reload {epoch}");
                            let seated = !room.seats_of(&s.me).is_empty();
                            s.begin_reload(room, epoch);
                            s.keep_record();
                            if !seated && !s.token.is_empty() {
                                // the computer stands in for this machine, which is here: take the seats back
                                p.send(Msg::Rejoin { token: s.token.clone(), intact: false, epoch });
                            }
                            continue;
                        }
                        Ok(Msg::Leave) if started => {
                            // the host saved and quit: the match stays held, the guest shows recover::HOST_LEFT
                            s.host_left = true;
                            s.bump();
                            break 'conn;
                        }
                        m => m,
                    };
                    let ev = match (m, &mut s.role) {
                        (Ok(m), Some(Role::Guest(g))) => g.on(m),
                        (Ok(_), _) => None,
                        (Err(_), _) if started || rejoining => {
                            // N10: the match's connection is gone: dial again; the room stays as it is
                            s.error = "Lost the connection to the host.".into();
                            s.host_lost = true;
                            s.peers.remove(HOST);
                            s.dgrams.remove(HOST);
                            s.bump();
                            break;
                        }
                        (Err(_), _) => {
                            s.close("Lost the connection to the host.");
                            break 'conn;
                        }
                    };
                    match ev {
                        Some(Event::Room) => {
                            if s.phase == Phase::Connecting {
                                s.phase = Phase::Open;
                            }
                            s.bump();
                        }
                        Some(Event::Started) => {
                            s.phase = Phase::Started;
                            s.lockstep();
                            s.bump();
                        }
                        Some(Event::Refused(why)) => {
                            s.close(&format!("The host refused: {why}"));
                            break 'conn;
                        }
                        Some(Event::HostLeft) => {
                            s.close("The host closed the lobby.");
                            break 'conn;
                        }
                        Some(Event::Joining) => {
                            s.joining = true;
                            s.bump();
                        }
                        None => {}
                    }
                }
                Some(m) = outbox.recv() => p.send(m),
                _ = &mut quit => {
                    let started = {
                        let mut s = lock(&sh);
                        let started = s.phase == Phase::Started;
                        s.close("You left.");
                        started
                    };
                    if !started {
                        p.send(Msg::Leave);
                    }
                    tokio::time::sleep(LEAVE_LINGER).await;
                    p.close("bye");
                    break 'conn;
                }
            }
        }
        // N10: the connection dropped mid-match: dial again after a while
        p.close("bye");
        tokio::select! {
            _ = tokio::time::sleep(REDIAL_EVERY) => {}
            _ = &mut quit => {
                lock(&sh).close("You left.");
                break 'conn;
            }
        }
    }
    {
        let mut s = lock(&sh);
        s.peers.clear();
        s.dgrams.clear();
    }
    t.close().await;
}

// ---------------------------------------------------------------- LAN

/// What an open host lobby says about itself on the LAN (JSON in its mDNS record).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Listing {
    /// The room's match id.
    pub id: String,
    /// The host's first player's name.
    pub name: String,
    /// Seats a joiner can take: nobody's, or in a continue lobby the computer's (N149); after the start, the seats
    /// the computer stands in for.
    pub open: u8,
}

/// How much of the mDNS record's user data a listing may fill (iroh's `UserData::MAX_LENGTH`, less its tag).
const LISTING_MAX: usize = 245 - 3;

impl Listing {
    /// As JSON short enough for the record: the name shortened if need be; None if even an empty name won't fit.
    fn fit(mut self) -> Option<String> {
        loop {
            let j = serde_json::to_string(&self).ok()?;
            if j.len() <= LISTING_MAX {
                return Some(j);
            }
            if self.name.pop().is_none() {
                eprintln!("pbnet: LAN listing: match id too long to list");
                return None;
            }
        }
    }
}

/// A lobby heard on the LAN: its host's endpoint ID (a join code) and listing.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct LanGame {
    pub code: String,
    #[serde(flatten)]
    pub listing: Listing,
}

/// What a [`Browse`] hears (`pbnet_lan_browse`).
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct LanList {
    /// `binding` (no endpoint yet), `open` (listening) or `closed` (it couldn't bind: `error` says why).
    pub state: &'static str,
    /// mDNS is on (false: this device can't hear the LAN, e.g. an iPhone without the multicast entitlement), or (N144,
    /// the desktop) the WebRTC browse can list this network's browser lobbies.
    pub lan: bool,
    pub error: String,
    /// In endpoint ID order. Hosts whose record isn't a listing are left out.
    pub games: Vec<LanGame>,
}

fn lan_games(hosts: Vec<LanHost>) -> Vec<LanGame> {
    hosts
        .into_iter()
        .filter_map(|h| Some(LanGame { code: h.id.to_string(), listing: serde_json::from_str(&h.listing).ok()? }))
        .collect()
}

type Slot = Arc<tokio::sync::Mutex<Option<Result<Transport, String>>>>;

/// An endpoint bound with no lobby, to hear the LAN's lobbies; a join takes it over ([`Browse::take`]), so the
/// host it heard is dialled from the endpoint that heard it. Dropped untaken, it closes the endpoint.
pub struct Browse {
    pub relay: Relay,
    rt: Handle,
    /// Locked while binding; None once taken.
    slot: Slot,
    /// N144, the desktop: a WebRTC browse beside the endpoint ([`Browse::with_nearby`]): the lobbies hosted in a
    /// browser or with Host for Browsers on this network (`nearby.rs`), which mDNS doesn't hear. None until bound.
    nearby: Arc<Mutex<Option<crate::rtc::Transport>>>,
}

impl Browse {
    /// Binds the endpoint `bind` makes (relay setting `relay`) on `rt`.
    pub fn new<B>(rt: &Handle, relay: Relay, bind: B) -> Browse
    where
        B: Future<Output = Result<Transport, String>> + Send + 'static,
    {
        let slot: Slot = Arc::new(tokio::sync::Mutex::new(None));
        let mut binding = slot.clone().try_lock_owned().expect("a new mutex is free");
        rt.spawn(async move { *binding = Some(bind.await) });
        Browse { relay, rt: rt.clone(), slot, nearby: Arc::default() }
    }

    /// N144: also lists the WebRTC lobbies the browse `bind` makes (`rtc::Transport::bind_browse`) finds.
    pub fn with_nearby<B>(self, bind: B) -> Browse
    where
        B: Future<Output = Result<crate::rtc::Transport, String>> + Send + 'static,
    {
        // held by the task until bound only: once the browse is dropped or taken, so is the WebRTC one (its task ends)
        let nearby = self.nearby.clone();
        self.rt.spawn(async move {
            match bind.await {
                Ok(t) => *nearby.lock().unwrap_or_else(|e| e.into_inner()) = Some(t),
                Err(e) => eprintln!("pbnet: LAN browse: no WebRTC browse: {e}"),
            }
        });
        self
    }

    /// N144: the WebRTC lobbies found (short codes and listings), and whether that browse can find any.
    fn nearby(&self) -> (bool, Vec<LanGame>) {
        let n = self.nearby.lock().unwrap_or_else(|e| e.into_inner());
        n.as_ref().map_or((false, vec![]), |t| {
            let games = t.lan().into_iter().filter_map(|h| Some(LanGame { code: h.id, listing: serde_json::from_str(&h.listing).ok()? }));
            (t.has_lan(), games.collect())
        })
    }

    /// N144: `code` (a short code) is a WebRTC lobby this browse lists, so a join needs no lookup to know it.
    pub fn lists_nearby(&self, code: &str) -> bool {
        self.nearby().1.iter().any(|g| g.code == code)
    }

    /// The lobbies heard now. Never waits.
    pub fn list(&self) -> LanList {
        let (state, lan, error, games) = match self.slot.try_lock().as_deref() {
            Err(_) => ("binding", false, String::new(), vec![]),
            // N144: mDNS's lobbies, then the WebRTC ones listed for this network
            Ok(Some(Ok(t))) => {
                let (near, mut games) = self.nearby();
                games.splice(0..0, lan_games(t.lan()));
                ("open", t.has_lan() || near, String::new(), games)
            }
            Ok(Some(Err(e))) => ("closed", false, format!("Couldn't go online: {e}"), vec![]),
            Ok(None) => ("closed", false, "taken by a join".into(), vec![]),
        };
        LanList { state, lan, error, games }
    }

    /// The endpoint, once bound, for a lobby to use (None if it couldn't bind).
    pub fn take(mut self) -> impl Future<Output = Option<Transport>> + Send + 'static {
        // the drop below closes nothing: the endpoint goes with the future
        let slot = std::mem::replace(&mut self.slot, Arc::new(tokio::sync::Mutex::new(None)));
        async move { slot.lock().await.take().and_then(Result::ok) }
    }

    /// A lobby's endpoint: `browse`'s if there is one with `relay` and it bound, else a new one.
    pub fn or_bind(browse: Option<Browse>, relay: Relay) -> impl Future<Output = Result<Transport, String>> + Send + 'static {
        let browse = browse.filter(|b| b.relay == relay);
        let taken = browse.map(Browse::take);
        async move {
            if let Some(t) = taken {
                if let Some(t) = t.await {
                    return Ok(t);
                }
            }
            Transport::bind(&relay).await
        }
    }
}

impl Drop for Browse {
    fn drop(&mut self) {
        let slot = self.slot.clone();
        self.rt.spawn(async move {
            if let Some(Ok(t)) = slot.lock().await.take() {
                t.close().await;
            }
        });
    }
}

// ---------------------------------------------------------------- C ABI

/// The process's runtime for the lobby's tasks (two worker threads, made on first use).
#[cfg(feature = "iroh")]
fn rt() -> &'static Runtime {
    static RT: OnceLock<Runtime> = OnceLock::new();
    RT.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("pbnet")
            .enable_all()
            .build()
            .expect("pbnet: no tokio runtime")
    })
}

/// N92, the browser: no threads, so the lobby's tasks run on this thread when the game pumps them ([`pump`]).
#[cfg(not(feature = "iroh"))]
fn rt() -> &'static Runtime {
    static RT: OnceLock<Runtime> = OnceLock::new();
    RT.get_or_init(|| tokio::runtime::Builder::new_current_thread().enable_time().build().expect("pbnet: no tokio runtime"))
}

/// N92, the browser: runs the lobby's and the connections' tasks that are due (a few rounds, so a message read
/// can be answered in the same frame). Called at the top of the C ABI's per-frame calls (`pbnet_lobby_state`,
/// `pbnet_step`), never with a lock held or from a task.
#[cfg(not(feature = "iroh"))]
pub(crate) fn pump() {
    for _ in 0..4 {
        rt().block_on(tokio::task::yield_now());
    }
}

/// The desktop's tasks run on their own threads.
#[cfg(feature = "iroh")]
pub(crate) fn pump() {}

/// N92: the lobby's runtime, for the lockstep's drain after a match (no threads in the browser).
#[cfg(not(feature = "iroh"))]
pub(crate) fn spawn(f: impl Future<Output = ()> + Send + 'static) {
    rt().spawn(f);
}

static LOBBY: Mutex<Option<Lobby>> = Mutex::new(None);
static BROWSE: Mutex<Option<Browse>> = Mutex::new(None);

fn global() -> std::sync::MutexGuard<'static, Option<Lobby>> {
    LOBBY.lock().unwrap_or_else(|e| e.into_inner())
}

/// The process lobby's room once its match started (what an online save records), else None.
pub fn started_room() -> Option<Room> {
    let g = global();
    let s = g.as_ref()?.snapshot();
    (s.state == Phase::Started).then_some(s.room).flatten()
}

fn browse() -> std::sync::MutexGuard<'static, Option<Browse>> {
    BROWSE.lock().unwrap_or_else(|e| e.into_inner())
}

/// A C string argument as UTF-8 (None: null or not UTF-8).
///
/// # Safety
///
/// `p` is null or a valid NUL-terminated string for the call.
unsafe fn arg<'a>(p: *const c_char) -> Option<&'a str> {
    if p.is_null() {
        return None;
    }
    // SAFETY: the caller guarantees a valid NUL-terminated string.
    unsafe { CStr::from_ptr(p) }.to_str().ok()
}

/// The C ABI's lobby with the game's hooks: the global lockstep's hold and silence (N10).
fn hooked(l: Lobby) -> Lobby {
    l.set_hooks(Arc::new(lockstep_c::hold), Arc::new(lockstep_c::quiet_ms));
    l.set_hidden_hook(Arc::new(lockstep_c::peer_hidden));
    l
}

/// `f` on the process lobby, if one runs (N10's C ABI in `recover.rs`).
pub(crate) fn with_global<R>(f: impl FnOnce(&Lobby) -> R) -> Option<R> {
    global().as_ref().map(f)
}

/// A setup JSON as `pbnet_lobby_host` takes it (N10's rejoin).
pub(crate) fn parse_setup(json: &str) -> Option<(Setup, Relay)> {
    setup(json)
}

/// Rejoins the match of record `r` as the process lobby (replacing one that runs).
pub(crate) fn rejoin_global((s, relay): (Setup, Relay), r: Rejoin) -> bool {
    if let Some(old) = global().take() {
        if old.lockstep_started() {
            lockstep_c::pbnet_lockstep_stop();
        }
        old.leave();
    }
    let code = r.code.clone();
    let rtc = crate::rtc::codes::offer_in(&code).is_some();
    let l = Lobby::rejoin(rt().handle(), bind_join(relay, &code, None), s, r, global_starter()).webrtc(rtc);
    *global() = Some(hooked(l));
    true
}

/// N139: the transport that joins `code`: WebRTC for a browser host's offer, or for a short code whose record on
/// the pkarr relay is one (a browser's lobby or a desktop's Host for Browsers: `signal.rs`); else the browse's
/// endpoint if it has `relay`, or a new one. The relay is asked for 8 s at most: no answer, no WebRTC.
pub(crate) fn bind_join(relay: Relay, code: &str, browse: Option<Browse>) -> impl Future<Output = Result<Transport, String>> + Send + 'static {
    let offer = crate::rtc::codes::offer_in(code).is_some();
    let short = crate::signal::short_in(code).filter(|_| relay != Relay::Off);
    // N144: a short code from the LAN tab's WebRTC list is one: no lookup either
    let listed = short.as_ref().is_some_and(|c| browse.as_ref().is_some_and(|b| b.lists_nearby(c)));
    async move {
        // N139a: in the browser every lobby is WebRTC: no lookup (the relay's requests are few)
        let rtc = offer
            || listed
            || cfg!(not(feature = "iroh"))
            || match short {
                Some(c) => matches!(tokio::time::timeout(Duration::from_secs(8), crate::signal::get(&c)).await,
                    Ok(Ok(Some((t, seq)))) if crate::signal::fresh(seq) && t.starts_with(crate::rtc::OFFER)),
                None => false,
            };
        if rtc {
            drop(browse);
            return Transport::bind_for(&relay, true, "").await;
        }
        Browse::or_bind(browse, relay).await
    }
}

fn setup(json: &str) -> Option<(Setup, Relay)> {
    let s: Setup = serde_json::from_str(json).map_err(|e| eprintln!("pbnet: lobby setup: {e}")).ok()?;
    if s.players.is_empty() || s.players.len() > SEATS {
        eprintln!("pbnet: lobby setup: 1 to {SEATS} players");
        return None;
    }
    let relay = Relay::parse(&s.relay, &s.relay_url);
    Some((s, relay))
}

/// Hosts a lobby (replacing one that runs): 1 if it is starting, 0 if `setup` isn't a valid setup (see
/// `pbnet.h`).
///
/// # Safety
///
/// `setup` is null or a valid NUL-terminated UTF-8 string, read during the call only. Thread-safe.
#[no_mangle]
pub unsafe extern "C" fn pbnet_lobby_host(setup_json: *const c_char) -> i32 {
    // SAFETY: the caller's contract on `setup_json`.
    let Some((s, relay)) = (unsafe { arg(setup_json) }).and_then(setup) else { return 0 };
    // a host doesn't browse: its own endpoint is the one listed
    browse().take();
    let rtc = s.webrtc;
    let l = Lobby::host(rt().handle(), async move { Transport::bind_for(&relay, rtc, "").await }, s, global_starter()).webrtc(rtc);
    *global() = Some(hooked(l));
    1
}

/// Joins the lobby at `code` (replacing one that runs): 1 if it is dialling, 0 if `setup` isn't valid or `code`
/// is empty. It dials from the LAN browse's endpoint when one runs with the same relay setting (ending the browse).
///
/// # Safety
///
/// `setup` and `code` are null or valid NUL-terminated UTF-8 strings, read during the call only. Thread-safe.
#[no_mangle]
pub unsafe extern "C" fn pbnet_lobby_join(setup_json: *const c_char, code: *const c_char) -> i32 {
    // SAFETY: the caller's contract on both strings.
    let (s, code) = unsafe { (arg(setup_json), arg(code)) };
    let (Some((s, relay)), Some(code)) = (s.and_then(setup), code.filter(|c| !c.trim().is_empty())) else { return 0 };
    // N96: a browser host's offer is joined over WebRTC (the browse's endpoint is iroh's)
    let l = if crate::rtc::codes::offer_in(code).is_some() {
        browse().take();
        let c = code.to_string();
        Lobby::join(rt().handle(), async move { Transport::bind_for(&relay, true, &c).await }, s, code, global_starter()).webrtc(true)
    } else {
        // N139: a short code may be a WebRTC lobby's
        Lobby::join(rt().handle(), bind_join(relay, code, browse().take()), s, code, global_starter())
    };
    *global() = Some(hooked(l));
    1
}

/// Leaves the lobby, if one runs (the host's closes for everyone), and ends the lockstep its start began. Safe to
/// call any time, from any thread.
#[no_mangle]
pub extern "C" fn pbnet_lobby_leave() {
    if let Some(l) = global().take() {
        if l.lockstep_started() {
            lockstep_c::pbnet_lockstep_stop();
        }
        l.leave();
    }
}

/// This machine's started match is over (call after `pbnet_lockstep_finish`): back to `PBNET_LOBBY_OPEN` with the
/// same people. The host reopens the room for everyone as a new match (new id, nobody ready, the seats and rules
/// kept); a guest takes the host's room after the match, which it may hear before or after this call. 1 if the lobby
/// was started; 0 otherwise (no lobby, not started). Safe to call any time, from any thread.
#[no_mangle]
pub extern "C" fn pbnet_lobby_back() -> i32 {
    global().as_ref().is_some_and(|l| l.back()) as i32
}

/// The lobby's `PBNET_LOBBY_*` state (`PBNET_LOBBY_NONE` with none). Safe to call any time, from any thread.
#[no_mangle]
pub extern "C" fn pbnet_lobby_state() -> i32 {
    pump();
    global().as_ref().map_or(PBNET_LOBBY_NONE, |l| lock(&l.shared).phase.c())
}

/// Counts the lobby's changes (0 with none): redraw when it moves. Safe to call any time, from any thread.
#[no_mangle]
pub extern "C" fn pbnet_lobby_gen() -> u32 {
    global().as_ref().map_or(0, |l| lock(&l.shared).gen)
}

/// Copies `s` into `buf` as snprintf does: at most `cap - 1` bytes and a NUL; returns `s`'s length.
///
/// # Safety
///
/// `buf` is null or points to `cap` writable bytes.
unsafe fn put(s: &str, buf: *mut c_char, cap: i32) -> i32 {
    if !buf.is_null() && cap > 0 {
        let n = s.len().min(cap as usize - 1);
        // SAFETY: the caller guarantees `cap` writable bytes at `buf`; n + 1 <= cap.
        unsafe {
            std::ptr::copy_nonoverlapping(s.as_ptr(), buf.cast::<u8>(), n);
            *buf.add(n) = 0;
        }
    }
    s.len().min(i32::MAX as usize) as i32
}

/// The lobby as JSON (`{"state":"none"}` with none), snprintf-style: writes at most `cap - 1` bytes and a NUL to
/// `buf`, returns the whole JSON's length (call again with a bigger buffer if it is `>= cap`).
///
/// # Safety
///
/// `buf` is null (only the length is returned) or points to `cap` writable bytes, used during the call only.
/// Thread-safe.
#[no_mangle]
pub unsafe extern "C" fn pbnet_lobby_json(buf: *mut c_char, cap: i32) -> i32 {
    let json = match global().as_ref() {
        Some(l) => serde_json::to_string(&l.snapshot()).unwrap_or_default(),
        None => r#"{"state":"none"}"#.to_string(),
    };
    // SAFETY: the caller's contract on `buf` and `cap`.
    unsafe { put(&json, buf, cap) }
}

/// This machine's picks for its seats in seat order: `characters[i]` and `teams[i]` for `n` seats. 1 if sent.
///
/// # Safety
///
/// `characters` and `teams` each point to `n` readable bytes (or are null with `n` 0), during the call only.
/// Thread-safe.
#[no_mangle]
pub unsafe extern "C" fn pbnet_lobby_picks(characters: *const u8, teams: *const u8, n: i32) -> i32 {
    let picks = if n <= 0 || characters.is_null() || teams.is_null() {
        vec![]
    } else {
        let n = (n as usize).min(SEATS);
        // SAFETY: the caller guarantees `n` readable bytes at each pointer.
        let (c, t) = unsafe { (std::slice::from_raw_parts(characters, n), std::slice::from_raw_parts(teams, n)) };
        c.iter().zip(t).map(|(&character, &team)| Pick { character, team }).collect()
    };
    global().as_ref().is_some_and(|l| l.picks(picks)) as i32
}

/// Guest: ready (nonzero) or not for the line-up it last saw. 1 if sent. Safe to call any time, from any thread.
#[no_mangle]
pub extern "C" fn pbnet_lobby_ready(ready: i32) -> i32 {
    global().as_ref().is_some_and(|l| l.ready(ready != 0)) as i32
}

/// Host: board, turns, bonus stars, team battle and the 4 seats' handicaps. 1 if applied.
///
/// # Safety
///
/// `handicaps` is null (all 0) or points to 4 readable bytes, during the call only. Thread-safe.
#[no_mangle]
pub unsafe extern "C" fn pbnet_lobby_settings(board: i32, turns: i32, bonus: i32, teams: i32, handicaps: *const u8) -> i32 {
    let mut h = [0u8; SEATS];
    if !handicaps.is_null() {
        // SAFETY: the caller guarantees 4 readable bytes.
        h.copy_from_slice(unsafe { std::slice::from_raw_parts(handicaps, SEATS) });
    }
    let b = board.clamp(0, 255) as u8;
    let t = turns.clamp(0, 255) as u8;
    global().as_ref().is_some_and(|l| l.settings(b, t, bonus != 0, teams != 0, h)) as i32
}

/// Host: the computer plays seat `seat` at `difficulty` (0..3), or the seat opens again (`difficulty` < 0). 1 if
/// applied. Safe to call any time, from any thread.
#[no_mangle]
pub extern "C" fn pbnet_lobby_cpu(seat: i32, difficulty: i32) -> i32 {
    if !(0..SEATS as i32).contains(&seat) {
        return 0;
    }
    let d = (difficulty >= 0).then(|| difficulty.min(255) as u8);
    global().as_ref().is_some_and(|l| l.cpu(seat as usize, d)) as i32
}

/// N149, continue lobby: this machine's player in seat `from` takes seat `to`, one the computer plays (the host's
/// at once, a guest's asked of the host). 1 if done or sent, 0 otherwise (no open lobby, seats out of range).
/// Thread-safe.
#[no_mangle]
pub extern "C" fn pbnet_lobby_take(from: i32, to: i32) -> i32 {
    if !(0..SEATS as i32).contains(&from) || !(0..SEATS as i32).contains(&to) {
        return 0;
    }
    global().as_ref().is_some_and(|l| l.take(from as usize, to as usize)) as i32
}

/// Host: starts the match with `seed` (0: one from the clock), ready guests or not (N148). 1 if started; else 0 and,
/// if `why` is not null, the reason snprintf'd into `why`/`cap`.
///
/// # Safety
///
/// `why` is null or points to `cap` writable bytes, during the call only. Thread-safe.
#[no_mangle]
pub unsafe extern "C" fn pbnet_lobby_start(seed: u64, why: *mut c_char, cap: i32) -> i32 {
    let r = match global().as_ref() {
        Some(l) => l.start(seed),
        None => Err("no lobby".into()),
    };
    match r {
        Ok(()) => 1,
        Err(e) => {
            // SAFETY: the caller's contract on `why` and `cap`.
            unsafe { put(&e, why, cap) };
            0
        }
    }
}

/// The board checkpoint of a started continue (the save's `SLSaveBoard` blob, `Room::checkpoint`): copies at most
/// `cap` bytes into `buf` and returns the blob's length; 0 when the lobby's started room continues no save (a new
/// match) or the blob is damaged.
///
/// # Safety
///
/// `buf` is null (only the length is returned) or points to `cap` writable bytes, used during the call only.
/// Thread-safe.
#[no_mangle]
pub unsafe extern "C" fn pbnet_lobby_checkpoint(buf: *mut u8, cap: i32) -> i32 {
    let Some(blob) = started_room().and_then(|r| r.checkpoint).and_then(|c| crate::save::unhex(&c.blob)) else { return 0 };
    if !buf.is_null() && cap > 0 {
        let n = blob.len().min(cap as usize);
        // SAFETY: the caller guarantees `cap` writable bytes at `buf`; n <= cap.
        unsafe { std::ptr::copy_nonoverlapping(blob.as_ptr(), buf, n) };
    }
    blob.len().min(i32::MAX as usize) as i32
}

/// The relay setting in a setup JSON (any other fields ignored).
#[derive(Deserialize)]
struct RelaySetup {
    #[serde(default)]
    relay: String,
    #[serde(default)]
    relay_url: String,
}

/// The lobbies heard on the LAN, as JSON snprintf'd into `buf`/`cap` (see `pbnet.h`); the first call (or one with
/// another relay setting) binds the browse endpoint. Returns the JSON's full length, or -1 if `setup` isn't JSON.
///
/// # Safety
///
/// `setup` is null or a valid NUL-terminated UTF-8 string, read during the call only; `buf` is null or points to
/// `cap` writable bytes, used during the call only. Thread-safe.
#[no_mangle]
pub unsafe extern "C" fn pbnet_lan_browse(setup_json: *const c_char, buf: *mut c_char, cap: i32) -> i32 {
    // N139a: the browser's browse is a task (`nearby.rs`): run it on the menu's polls too
    pump();
    // SAFETY: the caller's contract on `setup_json`.
    let relay = match unsafe { arg(setup_json) } {
        None => Relay::parse("", ""),
        Some(j) => match serde_json::from_str::<RelaySetup>(j) {
            Ok(r) => Relay::parse(&r.relay, &r.relay_url),
            Err(e) => {
                eprintln!("pbnet: LAN browse setup: {e}");
                return -1;
            }
        },
    };
    let mut b = browse();
    if b.as_ref().is_none_or(|b| b.relay != relay) {
        let r = relay.clone();
        let browse = Browse::new(rt().handle(), relay.clone(), async move { Transport::bind_browse(&r).await });
        // N144: the desktop hears browsers' lobbies (and Host for Browsers') by the network's public address too
        #[cfg(feature = "iroh")]
        let browse = browse.with_nearby(async move { Transport::bind_nearby(&relay).await });
        *b = Some(browse);
    }
    let json = serde_json::to_string(&b.as_ref().map(Browse::list)).unwrap_or_default();
    // SAFETY: the caller's contract on `buf` and `cap`.
    unsafe { put(&json, buf, cap) }
}

/// N92, a browser host: takes the answer a guest sent back for the code shown (`pbnet.h`). 1 if taken (the guest
/// then connects and is seated, or the lobby's `error` says why not), else 0 and why into `why`/`cap` as snprintf
/// (`why` may be null). Always 0 on the desktop, whose guests need no answer.
///
/// # Safety
///
/// `answer` is null or a valid NUL-terminated string, `why` null or `cap` writable bytes, for the call only.
#[no_mangle]
pub unsafe extern "C" fn pbnet_lobby_answer(answer: *const c_char, why: *mut c_char, cap: i32) -> i32 {
    // SAFETY: the caller's contract on `answer`.
    let r = match unsafe { arg(answer) } {
        Some(a) => crate::link::take_answer(a),
        None => Err("no answer".into()),
    };
    match r {
        Ok(()) => 1,
        Err(e) => {
            // SAFETY: the caller's contract on `why`.
            unsafe { put(&e, why, cap) };
            0
        }
    }
}

/// Ends the LAN browse (closing its endpoint), if one runs. Safe to call any time, from any thread.
#[no_mangle]
pub extern "C" fn pbnet_lan_stop() {
    browse().take();
}

#[cfg(all(test, feature = "iroh"))]
mod tests {
    use super::*;
    use n0_mainline::{Dht, Testnet};

    fn setup(name: &str, disc: &str) -> Setup {
        Setup {
            build: "0.1.0 test".into(),
            disc: disc.into(),
            players: vec![Player { name: name.into(), key: format!("key-{name}") }],
            relay: "off".into(),
            relay_url: String::new(),
            id: Some("m1".into()),
            short: false,
            resume: None,
            webrtc: false,
        }
    }

    /// A starter that hands the lockstep to the test.
    fn catch() -> (Starter, std::sync::mpsc::Receiver<(Config, Wire)>) {
        let (tx, rx) = std::sync::mpsc::channel();
        let tx = Mutex::new(tx);
        (Arc::new(move |c, w| drop(tx.lock().unwrap().send((c, w)))), rx)
    }

    fn bind(net: &Testnet) -> impl Future<Output = Result<Transport, String>> + Send + 'static {
        let dht = Dht::builder().bootstrap(&net.bootstrap).build().unwrap();
        async move { Transport::bind_with(&Relay::Off, dht).await }
    }

    /// Waits (20 s at most) until `l`'s snapshot passes `f`.
    async fn until(l: &Lobby, what: &str, f: impl Fn(&Snapshot) -> bool) -> Snapshot {
        for _ in 0..1000 {
            let s = l.snapshot();
            if f(&s) {
                return s;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        panic!("{what}: never; last {:?}", l.snapshot());
    }

    /// Two real endpoints in-process (relays off, a local DHT testnet): the guest joins by the host's ticket, both
    /// pick, the guest gets ready, the host starts, and both hold the same started room. A third joiner with another
    /// disc is refused; a fourth's seat opens again when it leaves.
    #[test]
    fn two_endpoints_reach_start() {
        let rt = Runtime::new().unwrap();
        rt.block_on(async {
            let net = Testnet::new(3).await.unwrap();
            let h = Handle::current();
            let host = Lobby::host(&h, bind(&net), setup("h", "GMPE01-00"), catch().0);
            let s = until(&host, "host open", |s| s.state == Phase::Open && !s.code.is_empty()).await;
            assert!(s.host && s.me == HOST);
            assert_eq!(s.seats, [0]);
            assert!(!host.ready(true), "the host is always ready");

            let guest = Lobby::join(&h, bind(&net), setup("g", "GMPE01-00"), &s.code, catch().0);
            let g = until(&guest, "guest seated", |s| s.state == Phase::Open).await;
            assert_eq!(g.seats, [1]);
            assert!(!g.host && g.me != HOST);
            until(&host, "host sees guest", |s| s.room.as_ref().unwrap().peers().len() == 2).await;

            // a pick, a rule, the guest ready for what it saw: start
            assert!(host.settings(2, 25, false, false, [0, 1, 0, 0]));
            assert!(guest.picks(vec![Pick { character: 6, team: 1 }]));
            until(&guest, "guest sees settings and pick", |s| {
                let r = s.room.as_ref().unwrap();
                r.board == 2 && r.seats[1].as_ref().unwrap().character == 6
            })
            .await;
            assert!(!host.snapshot().room.unwrap().all_ready(), "guest not ready");
            assert!(guest.ready(true));
            until(&host, "guest ready", |s| s.room.as_ref().unwrap().all_ready()).await;

            // another disc: refused, closed with why
            let pal = Lobby::join(&h, bind(&net), setup("p", "GMPP01-00"), &s.code, catch().0);
            let p = until(&pal, "pal refused", |s| s.state == Phase::Closed).await;
            assert!(p.error.contains("different disc"), "{}", p.error);

            // a fourth joins (ready cleared), then leaves: its seat is open again
            let late = Lobby::join(&h, bind(&net), setup("l", "GMPE01-00"), &s.code, catch().0);
            until(&late, "late seated", |s| s.state == Phase::Open).await;
            until(&host, "late in", |s| s.room.as_ref().unwrap().seats[2].is_some()).await;
            late.leave();
            // T1: the ver comes from the host. A guest that lags may not have seen the late joiner yet, so its own
            // "seat 2 empty" room can be an older one the host never goes back to.
            let ver = until(&host, "late gone", |s| s.room.as_ref().unwrap().seats[2].is_none()).await.room.unwrap().ver;
            until(&guest, "guest holds the host's ver", |s| {
                let r = s.room.as_ref().unwrap();
                r.ver == ver && r.seats[2].is_none()
            })
            .await;
            assert!(guest.ready(true));
            until(&host, "guest ready again", |s| s.room.as_ref().unwrap().all_ready()).await;

            host.start(9).unwrap();
            let hs = host.snapshot();
            assert_eq!(hs.state, Phase::Started);
            let gs = until(&guest, "guest started", |s| s.state == Phase::Started).await;
            let room = hs.room.unwrap();
            assert!(room.started && room.seed == 9);
            assert_eq!(gs.room.as_ref(), Some(&room), "guest holds the host's room");
            assert_eq!(room.seats[1].as_ref().unwrap().character, 6);
            assert_eq!((room.board, room.turns, room.bonus), (2, 25, false));
            assert!(room.seats[2].as_ref().unwrap().cpu && room.seats[3].as_ref().unwrap().cpu);
            assert!(!host.settings(3, 10, true, false, [0; SEATS]), "nothing after the start");
            host.leave();
            guest.leave();
        });
    }

    /// N89 over real endpoints: a guest whose Hello carries the host's own player key (two copies of the game
    /// sharing one profile) gets a seat and a fresh key of its own; the host keeps seat 0; both are humans at the start.
    #[test]
    fn a_guest_with_the_hosts_key_gets_its_own_seat() {
        let rt = Runtime::new().unwrap();
        rt.block_on(async {
            let net = Testnet::new(3).await.unwrap();
            let h = Handle::current();
            let host = Lobby::host(&h, bind(&net), setup("h", "GMPE01-00"), catch().0);
            let s = until(&host, "host open", |s| s.state == Phase::Open && !s.code.is_empty()).await;
            let guest = Lobby::join(&h, bind(&net), setup("h", "GMPE01-00"), &s.code, catch().0);
            let g = until(&guest, "guest seated", |s| s.state == Phase::Open).await;
            assert_eq!(g.seats, [1]);
            assert_eq!(g.room.as_ref().unwrap().seats[1].as_ref().unwrap().key, "key-h-2");
            let hs = until(&host, "host sees guest", |s| s.room.as_ref().unwrap().peers().len() == 2).await;
            assert_eq!(hs.seats, [0], "the host keeps its seat");
            assert!(guest.ready(true));
            until(&host, "guest ready", |s| s.room.as_ref().unwrap().all_ready()).await;
            host.start(3).unwrap();
            let gs = until(&guest, "guest started", |s| s.state == Phase::Started).await;
            let room = gs.room.unwrap();
            assert_eq!(room.seats.iter().flatten().filter(|s| s.human()).count(), 2);
            assert_eq!(room.peers().len(), 2);
            host.leave();
            guest.leave();
        });
    }

    /// Continue (N9) over real endpoints: a save written after a match of "h" and "g" is hosted by "g" this time;
    /// "h" joins and gets its seat back by key; both hold the same started room with the save's checkpoint. A save
    /// that can't be read closes the host's lobby with why.
    #[test]
    fn continue_a_save_on_two_endpoints() {
        let dir = std::env::temp_dir().join(format!("pbnet-continue-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let ident = Ident { build: "0.1.0 test".into(), disc: "GMPE01-00".into() };
        let pl = |n: &str| Player { name: n.into(), key: format!("key-{n}") };
        let mut played = Host::new("m1".into(), ident, &[pl("h")]);
        played.on("g-old", Msg::Hello { ident: Ident { build: "0.1.0 test".into(), disc: "GMPE01-00".into() }, players: vec![pl("g")] });
        played.on("g-old", Msg::Ready { ver: played.room().ver, ready: true });
        played.start(5).unwrap();
        let blob = vec![0x11u8; 0x19C];
        let save = crate::save::Save::new(played.room(), &blob, 600, Default::default()).unwrap();
        let path = save.write(&dir).unwrap();

        let rt = Runtime::new().unwrap();
        rt.block_on(async {
            let net = Testnet::new(3).await.unwrap();
            let h = Handle::current();
            let mut gs = setup("g", "GMPE01-00");
            gs.resume = Some(path.to_string_lossy().into_owned());
            let host = Lobby::host(&h, bind(&net), gs, catch().0);
            let s = until(&host, "host open", |s| s.state == Phase::Open && !s.code.is_empty()).await;
            assert_eq!(s.seats, [1], "g's seat by its key");
            assert!(s.room.as_ref().unwrap().resuming());

            let guest = Lobby::join(&h, bind(&net), setup("h", "GMPE01-00"), &s.code, catch().0);
            let g = until(&guest, "h seated", |s| s.state == Phase::Open).await;
            assert_eq!(g.seats, [0]);
            assert!(guest.ready(true));
            until(&host, "h ready", |s| s.room.as_ref().unwrap().all_ready()).await;
            host.start(8).unwrap();
            let gs = until(&guest, "guest started", |s| s.state == Phase::Started).await;
            let room = host.snapshot().room.unwrap();
            assert_eq!(gs.room.as_ref(), Some(&room));
            let c = room.checkpoint.as_ref().unwrap();
            assert_eq!(crate::save::unhex(&c.blob).unwrap(), blob);
            assert_eq!((room.id.as_str(), room.seed), ("m1", 8));
            host.leave();
            guest.leave();

            let mut bad = setup("g", "GMPE01-00");
            bad.resume = Some(dir.join("online").join("nope.json").to_string_lossy().into_owned());
            let l = Lobby::host(&h, bind(&net), bad, catch().0);
            let b = until(&l, "bad save", |s| s.state == Phase::Closed).await;
            assert!(b.error.starts_with("Couldn't continue the save"), "{}", b.error);
        });
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// N149: a continue started without the saved host "h" (the computer plays its seat): a newcomer joining after the
    /// start waits for the next resync point, then takes that seat and every peer reloads on epoch 1. A second one
    /// finds no seat.
    #[test]
    fn a_newcomer_takes_a_stand_in_seat_at_the_next_point() {
        let dir = std::env::temp_dir().join(format!("pbnet-n149-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let ident = Ident { build: "0.1.0 test".into(), disc: "GMPE01-00".into() };
        let pl = |n: &str| Player { name: n.into(), key: format!("key-{n}") };
        let mut played = Host::new("m149".into(), ident.clone(), &[pl("h")]);
        played.on("g-old", Msg::Hello { ident, players: vec![pl("g")] });
        played.start(5).unwrap();
        let blob = vec![0x22u8; 0x19C];
        let save = crate::save::Save::new(played.room(), &blob, 600, Default::default()).unwrap();
        let path = save.write(&dir).unwrap();

        let rt = Runtime::new().unwrap();
        rt.block_on(async {
            let net = Testnet::new(4).await.unwrap();
            let h = Handle::current();
            let mut gs = setup("g", "GMPE01-00");
            gs.resume = Some(path.to_string_lossy().into_owned());
            let host = Lobby::host(&h, bind(&net), gs, catch().0);
            let s = until(&host, "host open", |s| s.state == Phase::Open && !s.code.is_empty()).await;
            assert!(!host.point(), "not started");
            host.start(8).unwrap();
            until(&host, "host started", |s| s.state == Phase::Started).await;
            assert!(!host.point(), "nobody waiting");

            let (ns, nrx) = catch();
            let n = Lobby::join(&h, bind(&net), setup("n", "GMPE01-00"), &s.code, ns);
            let w = until(&n, "n joining", |s| s.joining).await;
            assert_eq!(w.state, Phase::Connecting);
            assert!(nrx.try_recv().is_err(), "no lockstep before the point");
            // a second newcomer: the one stand-in seat is promised
            let late = Lobby::join(&h, bind(&net), setup("late", "GMPE01-00"), &s.code, catch().0);
            let l = until(&late, "late refused", |s| s.state == Phase::Closed).await;
            assert!(l.error.contains("no seat"), "{}", l.error);

            assert!(host.point());
            assert_eq!(host.epoch(), 1);
            let ns = until(&n, "n started", |s| s.state == Phase::Started).await;
            assert!(!ns.joining);
            assert_eq!(ns.seats, [0], "h's seat, the computer's until now");
            let room = ns.room.unwrap();
            let s0 = room.seats[0].as_ref().unwrap();
            assert_eq!((s0.name.as_str(), s0.cpu, s0.key.as_str()), ("n", false, "key-n"));
            assert_eq!(host.snapshot().room.as_ref(), Some(&room));
            assert_eq!(n.epoch(), 1);
            assert!(host.go(1) && n.go(1));
            assert!(nrx.recv_timeout(Duration::from_secs(5)).is_ok(), "its lockstep starts with the reload");
            host.leave();
            n.leave();
        });
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// The host leaving closes the guest's lobby with words; a bad code closes the joiner's.
    #[test]
    fn host_leaving_closes_guest() {
        let rt = Runtime::new().unwrap();
        rt.block_on(async {
            let net = Testnet::new(3).await.unwrap();
            let h = Handle::current();
            let host = Lobby::host(&h, bind(&net), setup("h", "GMPE01-00"), catch().0);
            let s = until(&host, "host open", |s| s.state == Phase::Open).await;
            let guest = Lobby::join(&h, bind(&net), setup("g", "GMPE01-00"), &s.code, catch().0);
            until(&guest, "guest seated", |s| s.state == Phase::Open).await;
            host.leave();
            let g = until(&guest, "guest closed", |s| s.state == Phase::Closed).await;
            assert_eq!(g.error, "The host closed the lobby.");
            assert!(!guest.ready(true));

            let bad = Lobby::join(&h, bind(&net), setup("b", "GMPE01-00"), "not a code", catch().0);
            let b = until(&bad, "bad code", |s| s.state == Phase::Closed).await;
            assert!(b.error.contains("isn't a lobby code"), "{}", b.error);
        });
    }

    /// Three real endpoints start a match and run its lockstep on the lobby's connections: every seat's pads reach
    /// every peer (guest to guest through the host), all three run the same frames on the same pads, with the
    /// host's delay, and the hashes they swap agree.
    #[test]
    fn started_lobby_runs_the_lockstep() {
        use crate::lockstep::{Pad, Session, Step, IDLE};
        let rt = Runtime::new().unwrap();
        rt.block_on(async {
            let net = Testnet::new(3).await.unwrap();
            let h = Handle::current();
            let (hs, hrx) = catch();
            let host = Lobby::host(&h, bind(&net), setup("h", "GMPE01-00"), hs);
            let s = until(&host, "host open", |s| s.state == Phase::Open && !s.code.is_empty()).await;
            let (as_, arx) = catch();
            let a = Lobby::join(&h, bind(&net), setup("a", "GMPE01-00"), &s.code, as_);
            until(&a, "a seated", |s| s.state == Phase::Open).await;
            let (bs, brx) = catch();
            let b = Lobby::join(&h, bind(&net), setup("b", "GMPE01-00"), &s.code, bs);
            until(&b, "b seated", |s| s.state == Phase::Open).await;
            until(&host, "both in", |s| s.room.as_ref().unwrap().peers().len() == 3).await;
            for g in [&a, &b] {
                until(g, "sees three", |s| s.room.as_ref().unwrap().peers().len() == 3).await;
            }
            // N148: a is ready, b isn't; the host starts anyway and both run the match alike
            assert!(a.ready(true));
            until(&host, "a ready", |s| s.room.as_ref().unwrap().ready.len() == 1).await;
            assert!(!host.snapshot().room.unwrap().all_ready());
            assert!(!host.lockstep_started());
            host.start(7).unwrap();
            until(&a, "a started", |s| s.state == Phase::Started).await;
            until(&b, "b started", |s| s.state == Phase::Started).await;

            let got = |rx: &std::sync::mpsc::Receiver<(Config, Wire)>| rx.recv_timeout(Duration::from_secs(1)).unwrap();
            let lineup: Vec<_> = [got(&hrx), got(&arx), got(&brx)].into_iter().collect();
            let room = host.snapshot().room.unwrap();
            assert!(room.delay >= 2 && room.delay <= 15, "{}", room.delay);
            for (i, (c, _)) in lineup.iter().enumerate() {
                assert_eq!((c.me, c.peers, c.delay), (i as u8, 3, room.delay));
                assert_eq!(c.seats, [0, 1, 2, NO_PEER], "seat 4 is the computer's");
            }
            assert!(hrx.try_recv().is_err(), "started once");
            let mut peers: Vec<Session<Wire>> = lineup.into_iter().map(|(c, w)| Session::new(c, w)).collect();

            const FRAMES: u32 = 90;
            let pad = |p: usize, f: u32| Pad { button: 1 << p, stick_x: (f % 100) as i8, stick_y: p as i8, ..IDLE };
            let mut runs: Vec<Vec<[Pad; 4]>> = vec![vec![]; 3];
            let t0 = std::time::Instant::now();
            while runs.iter().any(|r| (r.len() as u32) < FRAMES) {
                assert!(t0.elapsed() < Duration::from_secs(20), "stuck at {:?}", runs.iter().map(Vec::len).collect::<Vec<_>>());
                for (p, sess) in peers.iter_mut().enumerate() {
                    if runs[p].len() as u32 >= FRAMES {
                        // keep sending (acks) so the others finish
                        sess.step(t0.elapsed().as_millis() as u64, &[]);
                        continue;
                    }
                    let f = sess.frame();
                    if f % lockstep::HASH_EVERY == 0 {
                        sess.set_hash(f, 0xabc + f as u64);
                    }
                    if let Step::Ready(pads) = sess.step(t0.elapsed().as_millis() as u64, &[pad(p, f + sess.delay())]) {
                        runs[p].push(pads);
                    }
                }
                tokio::time::sleep(Duration::from_millis(4)).await;
            }
            for p in 0..3 {
                assert_eq!(runs[p][..FRAMES as usize], runs[0][..FRAMES as usize], "peer {p} ran other pads");
                assert!(peers[p].desync().is_none());
            }
            let d = room.delay as usize;
            for (f, ran) in runs[0].iter().enumerate().take(FRAMES as usize) {
                let want = if f < d { [IDLE; 4] } else { [pad(0, f as u32), pad(1, f as u32), pad(2, f as u32), IDLE] };
                assert_eq!(*ran, want, "frame {f}");
            }

            // the match is over: b is back first, then the host (reopens for all), then a; then the next match
            assert!(b.back());
            let bs = b.snapshot();
            assert_eq!(bs.state, Phase::Open);
            assert!(!bs.room.as_ref().unwrap().started);
            assert!(host.back());
            assert!(!host.back(), "back once");
            let hs = host.snapshot();
            let open = hs.room.unwrap();
            assert_eq!(hs.state, Phase::Open);
            assert!(!open.started && open.seed == 0 && open.id != room.id && open.ver == room.ver + 1);
            assert_eq!(open.seats, room.seats);
            assert!(!host.lockstep_started());
            until(&b, "b hears the reopened room", |s| s.room.as_ref().is_some_and(|r| r.id == open.id)).await;
            // a still plays: it keeps the started room until it is back
            tokio::time::sleep(Duration::from_millis(100)).await;
            assert_eq!(a.snapshot().state, Phase::Started);
            assert_eq!(a.snapshot().room.unwrap().id, room.id);
            assert!(a.back());
            assert_eq!(a.snapshot().room.unwrap().id, open.id, "the host's room heard while playing");
            assert!(!host.snapshot().room.unwrap().all_ready(), "nobody ready after the match");
            for g in [&a, &b] {
                assert!(g.ready(true));
            }
            until(&host, "all ready again", |s| s.room.as_ref().unwrap().all_ready()).await;
            host.start(8).unwrap();
            until(&a, "a started again", |s| s.state == Phase::Started).await;
            until(&b, "b started again", |s| s.state == Phase::Started).await;
            for rx in [&hrx, &arx, &brx] {
                assert_eq!(got(rx).0.peers, 3, "a second lockstep");
            }
            assert!(host.lockstep_started());
            host.leave();
            a.leave();
            b.leave();
        });
    }

    /// Steps `peers` until each ran `frames` frames on its own pads (`pad(p, frame)`); every peer's runs.
    async fn run_lockstep(peers: &mut [crate::lockstep::Session<Wire>], frames: u32, pad: impl Fn(usize, u32) -> crate::lockstep::Pad) -> Vec<Vec<[crate::lockstep::Pad; 4]>> {
        use crate::lockstep::Step;
        let mut runs = vec![vec![]; peers.len()];
        let t0 = std::time::Instant::now();
        while runs.iter().any(|r: &Vec<_>| (r.len() as u32) < frames) {
            assert!(t0.elapsed() < Duration::from_secs(20), "stuck at {:?}", runs.iter().map(Vec::len).collect::<Vec<_>>());
            for (p, sess) in peers.iter_mut().enumerate() {
                let f = sess.frame();
                let local = if runs[p].len() as u32 >= frames { vec![] } else { vec![pad(p, f + sess.delay())] };
                if let Step::Ready(pads) = sess.step(t0.elapsed().as_millis() as u64, &local) {
                    runs[p].push(pads);
                }
            }
            tokio::time::sleep(Duration::from_millis(4)).await;
        }
        runs
    }

    /// N10 on two real endpoints: the guest's app "restarts" (its lobby is gone, a new one rejoins from a new
    /// endpoint with the token it was given); the host has both reload: the lobby goes on at epoch 1 with the
    /// rejoiner in its seat, the lockstep holds until each side's game took the room (`go`), and the new sessions
    /// run in step on the new connection. Then the host gives the seat to the computer while the guest is still
    /// connected: it is reloaded without it, asks for it back at once, and gets it with one more reload.
    #[test]
    fn a_restarted_guest_rejoins_by_token_and_both_reload() {
        use crate::lockstep::{Pad, Session, IDLE};
        let rt = Runtime::new().unwrap();
        rt.block_on(async {
            let net = Testnet::new(3).await.unwrap();
            let h = Handle::current();
            let (hs, hrx) = catch();
            let host = Lobby::host(&h, bind(&net), setup("h", "GMPE01-00"), hs);
            let held = Arc::new(std::sync::atomic::AtomicU32::new(0));
            let hh = held.clone();
            host.set_hooks(Arc::new(move || {
                hh.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            }), Arc::new(|_| Some(5000)));
            let s = until(&host, "host open", |s| s.state == Phase::Open && !s.code.is_empty()).await;
            let code = s.code.clone();
            let (as_, arx) = catch();
            let a = Lobby::join(&h, bind(&net), setup("a", "GMPE01-00"), &code, as_);
            until(&a, "a seated", |s| s.state == Phase::Open).await;
            assert!(a.ready(true));
            until(&host, "a ready", |s| s.room.as_ref().unwrap().all_ready()).await;
            host.start(9).unwrap();
            until(&a, "a started", |s| s.state == Phase::Started).await;
            let got = |rx: &std::sync::mpsc::Receiver<(Config, Wire)>| rx.recv_timeout(Duration::from_secs(5)).unwrap();
            let (hc, hw) = got(&hrx);
            let (ac, aw) = got(&arx);
            let pad = |p: usize, f: u32| Pad { button: 1 << p, stick_x: (f % 100) as i8, ..IDLE };
            let mut peers = vec![Session::new(hc, hw), Session::new(ac, aw)];
            let runs = run_lockstep(&mut peers, 60, pad).await;
            assert_eq!(runs[0][..60], runs[1][..60]);
            // the token came, privately
            for _ in 0..500 {
                if !lock(&a.shared).token.is_empty() {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            let token = lock(&a.shared).token.clone();
            assert_eq!(token.len(), 32);
            let st = host.status();
            assert!(st.running && st.host && st.waiting.len() == 1 && st.message == "Waiting for a", "{st:?}");

            // the guest's app is gone; a new one rejoins with the record
            let old_me = a.snapshot().me;
            a.leave();
            drop(peers);
            let r = Rejoin { code: code.clone(), id: "m1".into(), token, at: 0 };
            let (a2s, a2rx) = catch();
            let a2 = Lobby::rejoin(&h, bind(&net), setup("a", "GMPE01-00"), r, a2s);
            let g = until(&a2, "a2 reloaded", |s| s.state == Phase::Started && s.room.is_some()).await;
            assert_ne!(g.me, old_me);
            assert_eq!(g.seats, [1], "its seat back");
            assert_eq!(a2.epoch(), 1);
            until(&host, "host reloaded", |s| s.room.as_ref().unwrap().seats[1].as_ref().unwrap().peer == g.me).await;
            assert_eq!(host.epoch(), 1);
            assert!(host.status().reloading && a2.status().reloading);
            assert!(held.load(std::sync::atomic::Ordering::SeqCst) >= 1, "the host's game was held");
            // nothing runs before the game took the room
            assert!(hrx.recv_timeout(Duration::from_millis(200)).is_err());
            assert!(!host.go(0), "not the current epoch");
            assert!(host.go(1) && a2.go(1));
            let (hc, hw) = got(&hrx);
            let (ac, aw) = got(&a2rx);
            assert_eq!((hc.me, hc.peers, ac.me, ac.peers), (0, 2, 1, 2));
            let mut peers = vec![Session::new(hc, hw), Session::new(ac, aw)];
            let runs = run_lockstep(&mut peers, 60, pad).await;
            assert_eq!(runs[0][..60], runs[1][..60], "the reloaded sessions run in step");
            let d = peers[0].delay() as usize;
            assert_eq!(runs[0][d + 1], [pad(0, d as u32 + 1), pad(1, d as u32 + 1), IDLE, IDLE]);

            // the computer stands in for the guest, which is still there: it gets the seat back at once
            // under one lock: the guest's Rejoin (epoch 3) may come back before a second lock (N80)
            {
                let mut s = lock(&host.shared);
                assert!(s.stand_in(1));
                assert_eq!(s.book.epoch, 2);
            }
            until(&host, "seat back", |s| host.epoch() == 3 && s.room.as_ref().unwrap().seats[1].as_ref().unwrap().peer == g.me).await;
            let s = host.snapshot().room.unwrap();
            assert!(!s.seats[1].as_ref().unwrap().cpu && s.seats[1].as_ref().unwrap().name == "a");
            until(&a2, "a2 at epoch 3", |_| a2.epoch() == 3).await;
            assert!(!host.stand_in(0), "never the host");
            host.leave();
            let st = until(&a2, "host left", |_| a2.status().host_left).await;
            let _ = st;
            assert_eq!(a2.status().message, recover::HOST_LEFT);
            a2.leave();
        });
    }

    /// N11, N46, N44: a desync has every peer resync on a new epoch, decided by the host alone (a guest's `desync`
    /// only shows "Out of sync, going back to the last save point..."), never twice for one session. The resyncs never
    /// run out: one more from the same point holds first, tells every player so and for how long, and goes from
    /// `resync_poll` once its wait is over.
    #[test]
    fn a_desync_resyncs_everyone_and_repeats_wait_longer() {
        let rt = Runtime::new().unwrap();
        rt.block_on(async {
            let net = Testnet::new(3).await.unwrap();
            let h = Handle::current();
            let (hs, hrx) = catch();
            let host = Lobby::host(&h, bind(&net), setup("h", "GMPE01-00"), hs);
            let s = until(&host, "host open", |s| s.state == Phase::Open && !s.code.is_empty()).await;
            let (as_, arx) = catch();
            let a = Lobby::join(&h, bind(&net), setup("a", "GMPE01-00"), &s.code, as_);
            until(&a, "a seated", |s| s.state == Phase::Open).await;
            assert!(!host.desync(), "not started");
            assert!(a.ready(true));
            until(&host, "a ready", |s| s.room.as_ref().unwrap().all_ready()).await;
            host.start(9).unwrap();
            until(&a, "a started", |s| s.state == Phase::Started).await;
            let got = |rx: &std::sync::mpsc::Receiver<(Config, Wire)>| rx.recv_timeout(Duration::from_secs(5)).unwrap();
            got(&hrx);
            got(&arx);
            assert!(!a.desync(), "a guest waits for the host");
            assert_eq!(a.status().resync, desync::RESYNC_TEXT, "but says so");
            assert_eq!(a.status().held_s, 0);
            assert_eq!(a.epoch(), 0);
            for epoch in 1..=3u32 {
                if epoch == 1 {
                    assert!(host.desync(), "the first resync goes at once");
                } else {
                    let t0 = std::time::Instant::now();
                    assert!(!host.desync(), "resync {epoch} from the same start waits");
                    assert!(!host.desync(), "asked once");
                    let secs = (desync::BACKOFF_FIRST * (1 << (epoch - 2))).as_secs() as u32;
                    assert_eq!(host.status().resync, desync::held_text(secs));
                    assert_eq!(host.status().held_s, secs);
                    until(&a, "a told of the hold", |_| a.status().held_s == secs).await;
                    assert_eq!(a.status().resync, desync::held_text(secs), "the guest is told too");
                    assert!(!host.resync_poll(), "not yet");
                    while !host.resync_poll() {
                        tokio::time::sleep(Duration::from_millis(50)).await;
                    }
                    let waited = t0.elapsed();
                    let want = desync::BACKOFF_FIRST * (1 << (epoch - 2));
                    assert!(waited >= want && waited < want + Duration::from_secs(2), "{waited:?} for {want:?}");
                }
                assert_eq!(host.epoch(), epoch);
                assert!(!host.desync(), "one resync at a time");
                assert_eq!(host.status().resync, desync::RESYNC_TEXT, "going back now");
                until(&a, "a reloads", |_| a.epoch() == epoch && a.status().reloading).await;
                assert_eq!(a.status().held_s, 0);
                let room = a.snapshot().room.unwrap();
                assert_eq!(room.checkpoint, None, "no resync point yet: the match start");
                assert_eq!(room.peers(), host.snapshot().room.unwrap().peers());
                assert!(host.go(epoch) && a.go(epoch));
                assert_eq!(host.status().resync, "", "play goes on");
                got(&hrx);
                got(&arx);
            }
            assert_eq!(host.status().resyncs, 3);
            assert!(!host.status().reloading);
            host.leave();
            a.leave();
        });
    }

    #[test]
    fn delay_from_the_slowest_two_guests() {
        assert_eq!(delay_of(&[]), delay_for(0));
        assert_eq!(delay_of(&[150]), delay_for(150));
        // guest to guest is through the host: the two slowest legs
        assert_eq!(delay_of(&[40, 150, 100]), delay_for(250));
    }

    #[test]
    fn listing_fits_the_mdns_record() {
        let l = Listing { id: "m1".into(), name: "Ryan".into(), open: 3 };
        assert_eq!(l.clone().fit().unwrap(), r#"{"id":"m1","name":"Ryan","open":3}"#);
        let long = Listing { name: "é".repeat(300), ..l.clone() }.fit().unwrap();
        assert!(long.len() <= LISTING_MAX && long.contains("éé"), "{long}");
        assert_eq!(Listing { id: "x".repeat(300), ..l.clone() }.fit(), None);
        // heard back: only real listings, by their endpoint
        let id = iroh::SecretKey::generate().public();
        let games = lan_games(vec![LanHost { id, listing: l.clone().fit().unwrap() }, LanHost { id, listing: "not json".into() }]);
        assert_eq!(games, [LanGame { code: id.to_string(), listing: l }]);
        assert_eq!(serde_json::to_string(&games[0]).unwrap(), format!(r#"{{"code":"{id}","id":"m1","name":"Ryan","open":3}}"#));
    }

    #[test]
    fn browse_states() {
        let rt = Runtime::new().unwrap();
        let binding = Browse::new(rt.handle(), Relay::Off, std::future::pending());
        let failed = Browse::new(rt.handle(), Relay::Off, async { Err("no network".to_string()) });
        rt.block_on(async { tokio::time::sleep(Duration::from_millis(50)).await });
        assert_eq!(binding.list(), LanList { state: "binding", lan: false, error: String::new(), games: vec![] });
        let f = failed.list();
        assert_eq!((f.state, f.error.as_str()), ("closed", "Couldn't go online: no network"));
        assert!(rt.block_on(failed.take()).is_none());
        assert_eq!(serde_json::to_string(&binding.list()).unwrap(), r#"{"state":"binding","lan":false,"error":"","games":[]}"#);
    }

    /// A join takes the browse's endpoint over: the guest is seated as that endpoint.
    #[test]
    fn join_dials_from_the_browse_endpoint() {
        let rt = Runtime::new().unwrap();
        rt.block_on(async {
            let net = Testnet::new(3).await.unwrap();
            let h = Handle::current();
            let host = Lobby::host(&h, bind(&net), setup("h", "GMPE01-00"), catch().0);
            let s = until(&host, "host open", |s| s.state == Phase::Open && !s.code.is_empty()).await;
            let b = Browse::new(&h, Relay::Off, bind(&net));
            for _ in 0..500 {
                if b.list().state == "open" {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            assert_eq!(b.list().state, "open");
            let id = b.slot.lock().await.as_ref().unwrap().as_ref().unwrap().id().to_string();
            let guest = Lobby::join(&h, Browse::or_bind(Some(b), Relay::Off), setup("g", "GMPE01-00"), &s.code, catch().0);
            let g = until(&guest, "guest seated", |s| s.state == Phase::Open).await;
            assert_eq!(g.me, id);
            host.leave();
            guest.leave();
        });
    }

    /// On the LAN by mDNS: an open host is heard with its listing, joined by the code heard, its open seats follow
    /// the room and it is gone at the start. Needs multicast (as `transport::lan_listing_heard_by_mdns`): run with
    /// `cargo test -- --ignored`.
    #[test]
    #[ignore]
    fn lan_lobby_heard_joined_and_unlisted() {
        let rt = Runtime::new().unwrap();
        rt.block_on(async {
            let net = Testnet::new(3).await.unwrap();
            let h = Handle::current();
            let host = Lobby::host(&h, bind(&net), setup("h", "GMPE01-00"), catch().0);
            until(&host, "host open", |s| s.state == Phase::Open).await;
            let heard = |b: &Browse, f: &dyn Fn(&[LanGame]) -> bool| {
                let games = b.list().games;
                f(&games).then_some(games)
            };
            let wait = async |b: &Browse, what: &str, f: &dyn Fn(&[LanGame]) -> bool| {
                for _ in 0..300 {
                    if let Some(g) = heard(b, f) {
                        return g;
                    }
                    tokio::time::sleep(Duration::from_millis(50)).await;
                }
                panic!("{what}: never; last {:?}", b.list());
            };
            let b = Browse::new(&h, Relay::Off, bind(&net));
            let games = wait(&b, "host heard", &|g| g.iter().any(|g| g.listing.id == "m1")).await;
            let game = games.into_iter().find(|g| g.listing.id == "m1").unwrap();
            assert_eq!((game.listing.name.as_str(), game.listing.open), ("h", 3));
            assert!(b.list().lan);

            let guest = Lobby::join(&h, Browse::or_bind(Some(b), Relay::Off), setup("g", "GMPE01-00"), &game.code, catch().0);
            until(&guest, "guest seated", |s| s.state == Phase::Open).await;
            let b2 = Browse::new(&h, Relay::Off, bind(&net));
            wait(&b2, "one seat fewer", &|g| g.iter().any(|g| g.listing.id == "m1" && g.listing.open == 2)).await;
            assert!(host.cpu(3, Some(1)));
            wait(&b2, "cpu seat taken", &|g| g.iter().any(|g| g.listing.id == "m1" && g.listing.open == 1)).await;

            assert!(guest.ready(true));
            until(&host, "guest ready", |s| s.room.as_ref().unwrap().all_ready()).await;
            host.start(3).unwrap();
            wait(&b2, "unlisted at the start", &|g| !g.iter().any(|g| g.listing.id == "m1")).await;
            host.leave();
            guest.leave();
        });
    }

    /// N119: as `lan_lobby_heard_joined_and_unlisted` with an iPhone on either side (its Bonjour; here Avahi's
    /// libdns_sd): `cargo test --features bonjour -- --ignored bonjour`.
    #[cfg(feature = "bonjour")]
    #[test]
    #[ignore]
    fn bonjour_lan_lobby_heard_and_joined() {
        use crate::lan::Kind;
        let rt = Runtime::new().unwrap();
        rt.block_on(async {
            let net = Testnet::new(3).await.unwrap();
            let h = Handle::current();
            let bind_as = |kind: Kind| {
                let dht = Dht::builder().bootstrap(&net.bootstrap).build().unwrap();
                async move { crate::transport::Transport::bind_lan(&Relay::Off, dht, kind).await.map(Transport::Iroh) }
            };
            let wait = async |b: &Browse, what: &str, f: &dyn Fn(&[LanGame]) -> bool| {
                for _ in 0..300 {
                    let games = b.list().games;
                    if f(&games) {
                        return games;
                    }
                    tokio::time::sleep(Duration::from_millis(50)).await;
                }
                panic!("{what}: never; last {:?}", b.list());
            };
            for (hk, bk) in [(Kind::Multicast, Kind::Bonjour), (Kind::Bonjour, Kind::Multicast)] {
                // its own match ID: `lan_lobby_heard_joined_and_unlisted` may run beside it
                let host = Lobby::host(&h, bind_as(hk), Setup { id: Some("n119".into()), ..setup("h", "GMPE01-00") }, catch().0);
                until(&host, "host open", |s| s.state == Phase::Open).await;
                let b = Browse::new(&h, Relay::Off, bind_as(bk));
                let games = wait(&b, "host heard", &|g| g.iter().any(|g| g.listing.id == "n119")).await;
                let game = games.into_iter().find(|g| g.listing.id == "n119").unwrap();
                assert_eq!((game.listing.name.as_str(), game.listing.open), ("h", 3));
                let guest = Lobby::join(&h, Browse::or_bind(Some(b), Relay::Off), setup("g", "GMPE01-00"), &game.code, catch().0);
                until(&guest, &format!("{hk:?} host, {bk:?} guest: seated"), |s| s.state == Phase::Open).await;
                let b2 = Browse::new(&h, Relay::Off, bind_as(bk));
                wait(&b2, "one seat fewer", &|g| g.iter().any(|g| g.listing.id == "n119" && g.listing.open == 2)).await;
                guest.leave();
                host.leave();
                wait(&b2, "gone when it closes", &|g| !g.iter().any(|g| g.listing.id == "n119")).await;
            }
        });
    }

    /// The C ABI with no lobby, and bad setups refused (the one test touching the global lobby).
    #[test]
    fn c_abi_without_lobby() {
        pbnet_lobby_leave();
        assert_eq!(pbnet_lobby_state(), PBNET_LOBBY_NONE);
        assert_eq!(pbnet_lobby_gen(), 0);
        let mut b = [0 as c_char; 8];
        let n = unsafe { pbnet_lobby_json(b.as_mut_ptr(), b.len() as i32) };
        assert_eq!(n as usize, r#"{"state":"none"}"#.len());
        assert_eq!(unsafe { CStr::from_ptr(b.as_ptr()) }.to_str().unwrap(), r#"{"state"#);
        assert_eq!(unsafe { pbnet_lobby_json(std::ptr::null_mut(), 0) }, n);
        assert_eq!(pbnet_lobby_ready(1), 0);
        assert_eq!(pbnet_lobby_cpu(9, 1), 0);
        assert_eq!(pbnet_lobby_take(0, 1), 0);
        assert_eq!(pbnet_lobby_take(0, 9), 0);
        assert_eq!(unsafe { pbnet_lobby_picks([1u8].as_ptr(), [0u8].as_ptr(), 1) }, 0);
        assert_eq!(unsafe { pbnet_lobby_settings(0, 20, 1, 0, std::ptr::null()) }, 0);
        let mut why = [0 as c_char; 64];
        assert_eq!(unsafe { pbnet_lobby_start(1, why.as_mut_ptr(), 64) }, 0);
        assert_eq!(unsafe { CStr::from_ptr(why.as_ptr()) }.to_str().unwrap(), "no lobby");
        assert_eq!(unsafe { pbnet_lobby_host(std::ptr::null()) }, 0);
        assert_eq!(unsafe { pbnet_lobby_host(c"{\"build\":\"b\",\"disc\":\"d\",\"players\":[]}".as_ptr()) }, 0);
        assert_eq!(unsafe { pbnet_lobby_join(c"{}".as_ptr(), c"ABCD".as_ptr()) }, 0);
        assert_eq!(pbnet_lobby_state(), PBNET_LOBBY_NONE);
        assert!(started_room().is_none());
        assert_eq!(unsafe { pbnet_lobby_checkpoint(std::ptr::null_mut(), 0) }, 0);
        // a bad browse setup binds nothing
        assert_eq!(unsafe { pbnet_lan_browse(c"not json".as_ptr(), std::ptr::null_mut(), 0) }, -1);
        assert!(browse().is_none());
        pbnet_lan_stop();
    }

    #[test]
    fn setup_json_defaults() {
        let (s, r) = super::setup(r#"{"build":"b","disc":"d","players":[{"name":"n","key":"k"}]}"#).unwrap();
        assert!(s.short && s.id.is_none());
        assert_eq!(r, Relay::N0);
        let (_, r) = super::setup(r#"{"build":"b","disc":"d","players":[{"name":"n","key":"k"}],"relay":"off"}"#).unwrap();
        assert_eq!(r, Relay::Off);
    }

    /// The started lobby's JSON as `pbnet_lobby_json` gives it: the C reader (netplay_match_from_lobby,
    /// src/port/netplay.c) is tested against this same file by tools/netplay/tick_gate_test.sh.
    #[test]
    fn started_json_fixture() {
        let s = Setup { players: vec![Player { name: "A \"quoted\" name".into(), key: "k".into() }], ..setup("h", "d") };
        let mut h = Host::new("m1".into(), s.ident(), &s.players);
        h.settings(3, 25, false, true, [0, 2, 9, 1]);
        h.cpu(2, Some(3));
        h.start_with(0xFEDC_BA98_7654_3210, 4).unwrap();
        let snap = Snapshot {
            state: Phase::Started,
            host: true,
            me: HOST.into(),
            code: "ticket".into(),
            short: String::new(),
            error: String::new(),
            seats: h.room().seats_of(HOST),
            room: Some(h.room().clone()),
            gen: 9,
            answer: String::new(),
            webrtc: false,
            joining: false,
        };
        let json = serde_json::to_string(&snap).unwrap();
        assert_eq!(json, include_str!("../../tools/netplay/lobby_started.json").trim_end(), "regenerate the fixture: {json}");
    }
}
