# How Clippond is put together

This file says how the parts work together and why they are as they are. Change it when the code changes.

## Crates

| Crate | Owns |
|---|---|
| `clippond-clipboard` | The `Clipboard` trait, `fake`, `macos`, `linux`, and two binaries: `clippond-clipboard-helper` (shipped, macOS only) and `clippond-other-app` (tests only). `SystemClipboard` is the one for this system |
| `clippond-core` | Everything between the clipboard and the network. `api.rs` is the only thing a UI needs |
| `clippond` | Command line, headless daemon, and the fault-injecting proxy for tests |
| `clippond-desktop` | The app for macOS and Linux: icon, popup and pairing screen |
| `clippond-update` | Whether there is a new version, when to look, and whether a file is what we signed. `clippond-sign` makes the keys and signs a release |
| `clippond-android` | What the Android app in `android/` sees of the engine |

## Core modules

| File | Job |
|---|---|
| `api.rs` | Commands in, one complete `View` out, plus `Event`s for measuring speed |
| `clip/` | Which clip wins. Pure logic, no I/O, no clock of its own. `meta.rs` is what travels with a clip, `clock.rs` the clock that all devices share |
| `members/` | Paired devices, introductions and removal records, and how two lists are merged |
| `store/` | The files in the profile folder, and what to do with a damaged one |
| `clock.rs`, `latch.rs` | Wall time and time since the start of the computer, and a signal that is given once |
| `identity.rs`, `tls/` | Device key, and TLS 1.3 pinned to it, with X25519 |
| `wire/` | Messages and framing |
| `net/` | `Net` trait: real TCP, or an in-memory network for tests |
| `connection/` | One proven connection: framing, sending without a task hop, proof of life |
| `peer/` | One supervisor task per paired device. The supervisor, dialling, connections, sending, receiving and what the user sees have a file each |
| `caller_limits/` | Who may take up our time before proving who they are |
| `pairing/` | QR and six-digit pairing over one TLS stream: the offer on the screen, the link in the QR code, and the exchange between the two devices |
| `discovery/` | Finds devices on the local network with mDNS: packets, one socket for each interface, and who is near |
| `engine/` | Ties it together. `Engine::start(Config) -> Engine`. One file for each job: the clipboard, commands, the list of devices, pairing, listening, addresses, sleep, saving, and what the view shows |
| `control/` | JSON lines over a Unix socket in the profile folder: the server, its client, and the lock on the profile |
| `testing/` | In-memory network, controllable clock and the traffic shaper. Feature `testing` |

## Engine

```rust
pub struct Config {
    pub dir: PathBuf,                       // the profile folder
    pub name: Option<String>,               // overrides settings
    pub platform: String,                   // "macOS"
    pub listen: SocketAddr,                 // default [::]:48653, port 0 = any
    pub advertise: Option<Vec<PathAddr>>,   // replaces the detected addresses
    pub extra_peers: Vec<PathAddr>,         // --peer: tried for every paired device
    pub mdns: Mdns,                         // Off | On | LoopbackOnly
    pub timings: Timings,                   // every interval and limit, with defaults
    pub clipboard: Arc<dyn Clipboard>,
    pub net: Arc<dyn Net>,
    pub clock: Arc<dyn Clock>,
    pub inline_clipboard: Option<Duration>, // tests with a paused clock run clipboard jobs in place, writes after this long
}
impl Engine {                               // cheap to clone
    pub async fn start(config: Config) -> io::Result<Engine>;
    pub fn send(&self, command: Command);   // never blocks, callable from any thread
    pub fn view(&self) -> watch::Receiver<Arc<View>>;
    pub fn events(&self) -> broadcast::Receiver<Event>;
    pub async fn stopped(&self);            // resolves after Shutdown has said goodbye
    pub fn is_busy(&self) -> bool;          // a clip is on its way, so this is no moment to end the app
    pub fn discovered(&self, discovery_id: &str, addrs: Vec<PathAddr>);  // the seam for mDNS
}
```

- `SyncState` sits behind one mutex. Peer tasks and the clipboard worker call it directly, so a decision is one short lock and never a trip through another task. Never hold the lock across an `await`, a clipboard call or a hash of large content.
- Clipboard reads and writes block, so one OS thread does them in order. It skips jobs that a newer one has made pointless.
- A received clip is written with the last known `Generation` as `expected`. If the user copied something meanwhile, the write is refused and their copy wins. There is no way to write without one.
- After `Changed`, in order: ours (`own_clip`) → note the generation and stop. Transient or auto-generated → note it and stop. Anything else gets its stamp at once, as a copy that stays here. Concealed, Apple remote and files stay that way. The rest is read, normalised and sent under that stamp, however long the app took to hand it over.
- A marker of ours is our own doing only if it names the current clip, the one being written, or a state we remember writing. A write that seemed to fail counts too, see below. Otherwise the user has fetched an old clip from a clipboard history, and that is a copy like any other. `last-clip.json` then remembers it with its marker, so that it keeps its time over a restart.
- `Event::Current` says what is on the clipboard when watching begins, at the start and after a pause. With our marker, at the first look after a start, it is the clip that `last-clip.json` describes, or else one from an unknown time that anything may replace. After a pause we know what we wrote, so an old clip that we didn't just write was fetched by the user and counts as copied now. Without our marker, it is the user's own copy. Nobody knows when they made it, so it counts as made now and stays here. An older clip never replaces it.
- **Until then nothing is taken in and nothing is given away**, at the start and after every pause. Others connect within milliseconds, and looking takes longer. An older clip that was taken in meanwhile would replace what the user copied while the app was off. After a pause we would still offer a one-time code that has been cleared. So our greeting says that we are `looking` and names no clip. Others keep theirs back and show it as waiting. With `Current` we greet everybody again, and the ordinary comparison decides. If the clipboard says nothing for 10 s, we stop saying `looking` and refuse what comes, so that the sender shows a failure and not an endless wait. Devices stay connected, and a late `Current` puts everything right.
- A helper that is replaced needs none of this. We still know the generation from before, so a write is refused if anything was copied in the gap.
- **Empty means that nothing at all is there.** `Snapshot.empty` says so. A copy in formats we don't know has no `formats`, but it is the user's own, and it stays here like any other that can't be sent. Some apps clear the clipboard and fill it a second later, under the same generation. If that happens during a pause, it is still found as a copy.
- **A write that seemed to fail may have worked**, for example if the helper took too long to answer. So the last eight such clips are remembered until the clipboard changes in some other way. If one turns up, it is ours, with the stamp it had. It replaces nothing newer and is not written again.
- An emptied clipboard where we held a clip counts as a copy that stays here, whether we saw it happen or find it after a pause. Password managers clear a one-time code after a while. From then on this device gives the old clip to nobody, stops sending it, and takes it from nobody. Clearing is not passed on, so a device that already has the clip keeps it, and may still hand it to a third one for five minutes. An empty clipboard at the start means nothing, because restarting the computer empties it too.
- What a copy is never depends on the order in which the app lists its formats:
  - Real plain text counts for most, and travels with HTML and RTF. So a spreadsheet cell, which comes with a picture of itself, travels as text, even if the cell holds an address.
  - Text of nothing but white space and U+FFFC, which marks where something else stood, counts as none if there is a picture or an address. U+FFFC never travels without other text. Spaces that somebody copied by themselves do.
  - The exception is an image copied from a web page, as Safari does it. It comes with the address of the page or image, once as `public.url` and once as text. If there is an image, a separate address, and text that is nothing but a web address, the image counts. HTML and the address go along, the address as text.
  - Without plain text, an image counts if there is one, together with HTML. That is what "Copy image" in other browsers looks like. Otherwise HTML and RTF travel alone.
  - An address without text travels as text.
  - Text that turns out to be empty counts for nothing.
- `read` takes formats in the order of what matters. If the first one is too large, the copy is not sent and leaves a notice, which happens above 50 MB. Any other that doesn't fit beside it is left out. RTF over 1 MB is always left out.
- What waits for the clipboard thread is one change, one write and one change of activity, not a queue. A write names the state it replaces, so it can never cover a copy that we have not looked at yet.
- A panic in the clipboard costs that one job. The thread goes on, and the user is told with `ClipboardFailed`.
- Sending writes straight to the socket from the thread that has the clip. The connection's own task only finishes what did not fit.
- The preview of a clip is made of the first 4 KB of its text, up to 200 characters. It is one line, without control characters or marks that turn the direction of writing, so a clip can't pass for something else in a window. The clip itself is never changed.
- `View` is recomputed whole and sent through a `watch` channel only when it differs. Numbers that change with every heartbeat would make it differ all day. So `rtt_us` moves only when it changes by half (and by 2 ms), and `last_contact_ms` stands still while a device is connected.
- **Not running.** A task looks at the boot clock every second. If more than 5 s are missing, the computer slept or the process was stopped. What waits in the connections is as old as that, so all of them are dropped unread and made again, except while a phone sleeps with its screen. Many threads go on at the same moment, and whoever reads a message may be ahead of that task. So everybody looks at the clock, under one lock that counts the stops. A connection remembers the count from when it began, before its handshake, and reads nothing more once that has changed. Waking up counts as well.

## Connections

- **Two kinds**, told apart by `Hello.bulk`. Control connections carry everything small. One bulk connection per device carries content over 256 KB, so text never waits behind an image.
- **A connection counts only after `Hello` arrives from the other side.** In TLS 1.3 a client finishes its handshake before the server has judged its certificate.
- **Accepting.** Peek at the ALPN before choosing a config. `clippond/1` needs a trusted key. `clippond-pair/1` is refused unless the pairing window is open, and so is a caller that names no protocol. A handshake gets 5 s. The pairing that may follow has its own limit for each step. See "At the door".
- **Dialling** tries every known address of a class at once, 3 s limit for the whole attempt including `Hello`. The first to prove the right key and send its `Hello` wins, and only the winner gets a `Hello` back. The others were never counted by either side, so closing them can't upset the one that was kept.
- **Our own addresses.** If the system can't list them, the last ones stay and it is asked again every 5 s. An empty list would tell the others that we can't be reached.
- **Addresses from other devices**, in a greeting, a device list, a link or mDNS, are not dialled if they are loopback, link-local, multicast or unspecified. Loopback is allowed when this device itself listens or looks for others only there. Addresses the user gave are always tried.
- **One connection per path class** (LAN, VPN). A second in the same class happens when both sides dial together. The device with the smaller ID keeps the newest, and sends `Goodbye{Duplicate}` on the others. The other device follows, but holds two of a kind at most and closes the oldest itself. The same rule covers bulk connections. So a device has six connections at the very most, whatever it does, and one unfinished clip between them.
- **`Hello.vpn`** is the dialler's word on which class a connection belongs to. The other side can't always tell from the address, and if they disagreed they would each close what the other kept.
- **A different `Hello.session`** means the peer restarted, so every older connection to it is dead. Drop them at once.
- **Who is heeded.** What a connection brings counts only while we keep it, the device is still paired, and it belongs to the device's present session. That is checked under the same lock as the change itself. One that we chose to close as a duplicate may still bring news until it ends, because the other side doesn't know yet.
- **A bulk greeting brings no news.** It may have been under way while the device paused or got a new name, and only the control connections are in step with that. So name, addresses, pause and clip in it are ignored.
- **Choosing a path.** Lowest smoothed round trip, with LAN preferred when the two are close. Never by class alone.
- **Spare.** Desktops keep one connection of each class for which addresses are known. A missing spare is retried every 30 s and on every kick.
- **Hedging.** A small clip with no `Ack` after 300 ms is sent again on the spare. The clip ID makes repeats harmless.

### At the door

- Each address has 4 places for unfinished handshakes, and all strangers together have 32. An IPv6 address counts as its /64. When they are full, the address with the most callers makes room, by the one of them that came first. A device needs milliseconds and a silent stranger takes seconds, so holding places keeps nobody else out. Nor does calling without a break from a few addresses. From 32 addresses or more it does keep out devices that were not here in the last day, for as long as it lasts.
- Pairing has 8 places of its own. An address where a paired device proved itself in the last day has 8, out of 64 of their own.
- 30 failures from an address within a minute of the first, and it is ignored for a minute. The next failure after that minute starts a new count. Failures are remembered for a limited number of addresses. When that is full, a new offender takes the place of whoever has the fewest, so a crowd can't hide one that keeps failing. Only what somebody did wrong counts: an unknown key, garbage, 5 s of silence. Hanging up doesn't, because a network that comes and goes looks the same. One success clears the count. An address where a paired device was lately is never ignored, or a hostile device could talk two honest ones into ignoring each other.

### Staying honest

- Any message from the peer counts as an answer. With none for 3 s (15 s on battery) send `Ping`. No answer within 2 s and the connection is dropped. That notices an idle dead peer within 5 s. The limit runs from the ping or from the last byte received, whichever is later, so a slow transfer is not mistaken for a dead one.
- Sending a clip also sends a `Ping` that must be answered within 1.5 s. It goes in front of the clip, because a slow link may need longer than that for the clip itself.
- `Probe` pings every device at once. The UI sends it whenever a window opens. After a network change fresh dials start alongside. After waking nothing old is kept.
- `Connected` becomes `Checking` when an answer is 600 ms overdue. With no connection it is `Reconnecting` for 20 s after the last contact, then `NotReachable` with a reason. The reason is a whole sentence with advice, and `Device.why` is the same as a value, for a row with room for a few words. `Goodbye{Sleeping}` gives `Asleep`. A process that said it was quitting never comes back, so a connection it was still making at that moment is dropped.
- A TLS alert refusing our key means the other device no longer trusts us. Say so, and say to pair again. It takes two refusals in a row on one kind of path, so that a device which has only just been paired is not called untrusted. Any other failure in between starts the count again.

### Reconnecting

Retry at once, then after 0.25, 0.5, 1, 2 and 5 s, then every 10 s, each up to 20% sooner. The waits count from the start of an attempt, so a device that was away for long is found within 10 s of its return. An attempt that fails always leads to another.

- **The first 30 s** (`Timings.eager_for`) after losing a device, or after starting, a fresh attempt begins at least every second (`eager_every`). Nobody tells us when a line works again, and an attempt that began before that may hang for its whole 3 s. So the fresh one runs beside those still waiting, three at once for each kind of path, and the first to succeed ends the others. The time a line takes to come back is then a second at most.
- **When there is no such haste.** On battery, after a goodbye, and with a device that is there but refuses us, hangs up before greeting us, or keeps breaking connections within 5 s of their being made. Those meet the growing waits, or a faulty peer would have us dialling in a tight loop. Attempts that nobody answered in the first 30 s don't lengthen the waits beyond a second, so one that hangs up once on its return is not left alone for 10 s.
- **What it costs.** Dials in the simulated network to a device with one address, after 10 s, a minute and an hour: 9, 32 and 424 if packets vanish, 12, 39 and 433 if dialling fails at once. Without the haste, 3, 9 and 404, or 5, 10 and 403. So it is 23 to 29 more in the first minute, and then about 7 a minute as ever.
- **File handles.** Every dial needs one, and a program that launchd starts gets 256. About 17 absent devices with five addresses each would use them up. So the app and the daemon raise their own limit to 8192 when they start.
- **A network change** also dials fresh connections beside the old ones, which may lead nowhere now.
- **A kick** (network change, wake, a window that opens) resets the waits and retries at once. An attempt that has had 250 ms by then is given up, as it may be stuck on a network that has gone. An address that discovery has just found starts an attempt of its own and ends none. See "What is dialled" under Discovery.
- If the supervisor task panics, the engine starts another.

### Clips

- Up to 256 KB goes inside `Clip`. Up to 10 MB is announced with `Clip` on the control connection and pushed on the bulk one straight away. Up to 50 MB waits for `Want`, which a desktop sends by itself.
- The bulk stream starts with the same `Clip` message, then `Chunk`s from offset 0. It describes itself, because it can arrive before the announcement.
- The sender drops a transfer the moment a newer clip or a refusal arrives. The receiver checks the hash before anything else sees the content.
- A `Ping` follows each chunk. Its answer is the progress the user sees. If no chunk is confirmed for 5 s while some are waiting, the bulk connection is reset and the clip starts over. Other traffic on that connection doesn't count, nor does an answer to a ping that was never sent.
- If there is no bulk connection when one is needed, either side opens it.
- The receiver sends `Ack{Received}` as soon as the content is complete and `Ack{Applied}` once the clipboard has it.
- The device that dialled the best control connection opens the bulk one, right after connecting.

- If everything was sent and nothing came of it, the sender announces the clip again with the next heartbeat. The receiver asks for what it does not have and is not receiving.

### Which clip wins

What a device holds is one register, and the later stamp wins. That is the whole rule, for a clip just copied, one that waited while two devices were apart, and one passed on by a third. So it does not matter in what order clips arrive, how often, or by which route.

- **A stamp is the time of copying by a clock that all the devices share.** Each follows the fastest one it has heard of. It starts from its own wall clock and runs on between messages, by the boot clock. `Hello`, `Ping` and `Pong` carry the time. So does the stamp of every clip that is offered.
- **When a device learns that its clock was slow, it moves its clip's stamp along.** For a clip copied here that is exact: the moment of copying by the corrected clock. One that came from elsewhere may have been stuck on its way for a while, so it moves only if the clock was wrong by more than 5 s. Its own device does it better. What counts is the whole correction since the clip got its stamp, or small ones would add up unseen.
- **What remains of that.** If its own device has gone, a clip can be up to 5 s behind for each device it was handed on by. So with clocks that differ by seconds, and devices that meet only in pairs, an older copy can win against one made that much later. Closing the gap would need the clock of every device on the way to travel with the clip.
- **`Hello`, `Ping` and `Pong` say what the sender holds**: ID, stamp, age, and whether it is private. They also say whether the sender is paused, or still looking at its clipboard, as a greeting can be out of date by the time it arrives. Whoever holds something later sends it. This is the whole of catching up, and it also mends whatever else went wrong within one heartbeat.
- **A clip from a third device is passed on** only if somebody still lacks it after 2 s. Otherwise its own device sees to it.
- **The same ID with a later stamp** raises ours, and nothing is written. The same content under a new ID, because somebody copied it again, gives the current clip that new ID and stamp, and nothing is written either. Where the system doesn't tell us of every copy, it is written, as the clipboard may show something else by now. The hash covers formats and sizes too. So a later clip under a new ID that has the hash of ours but other formats or sizes can't be right, and is refused as damaged without asking for its content.
- **`Ack{Applied}`** means that the clip is on the clipboard at this moment, never that it once was. Every `Ack` names the stamp it answers, so what was said about an earlier stamp settles nothing for a later one. It is the stamp as it was sent, even if the receiver took the clip for an earlier one (see "Made-up times"), because the sender knows no other. A phone can only say that it once was, as it doesn't hear of what is copied on it.
- A clip that could not be written is not held. The clipboard still shows the one before, so that is what the device goes on holding. If it said it held nothing, others would give it something older. The sender is told, and offers the clip again when they next greet each other. The same goes for a clip that was received and never confirmed, because the refusal can be lost with the connection.
- A clip refused because something newer is there is offered again only once the device names what it holds, or greets. While the newer one is still being written the device names nothing, and offering again then would go round and round until it is there.
- A clip over five minutes old is never sent by itself. The device entry shows `has_older_clip` instead. `GetLastClip` sends an empty `Want`, and the other side then treats its clip as copied again just now. A phone sleeps with its screen (`sleep_limit: None`), often for hours. So in the first five seconds after it wakes it asks by itself for a clip that was copied while it slept, as nobody can have copied anything on it since. That `Want` names the clip, which then comes with its old stamp and replaces nothing on any other device.
- What is on its way to a device is always the current clip. It is dropped when something else is copied, when the last connection goes, on a pause and on removal. The next greeting decides afresh. Ages are worked out as a message is sent.
- Copying is not echoed. Content that comes back within a second of our writing it, with the same or fewer formats, is some program's doing.
- Three rewrites of our clips by a program within 10 s, and copies stay here until the user does something, or nothing was rewritten for a minute.

An earlier version let the two sides of a greeting agree on a winner, whose clip then got a new stamp above both clocks. A stamp made up like that could pass a copy that was still on its way from a third device, and the older one won. A corrected stamp still says when the clip was copied, so it can't.

**Made-up times.** One hostile clip could take the last stamp there is, and nobody's next copy could beat it. So another device can move our clock by 100 years at most, and again after 5 s. At that rate it needs most of a year to reach the end of the numbers. A later stamp or time is not refused. We go as far as we can, and the clip counts as copied just now until we get there.

There used to be fixed limits, 10 years ahead of a device's own clock for a stamp and 9 for following. Any limit like that has an edge. A stamp just inside it for one device is outside it for another whose clock is a little behind, and the two are parted for as long as their clocks differ. Cutting the stamp down to the limit instead of refusing it doesn't help, because the first device still holds the later one. With steps, both come to the same time after a few seconds, and what was copied meanwhile gets its right stamp then. If a hostile device keeps at it for a minute, a device that was away takes about a minute to follow.

A counter above 2^20 is refused. Honest ones stay tiny.

The shared clock is not saved by itself. After a restart it starts from our own wall clock, and at least from the stamp of the clip in `last-clip.json` plus its age. Otherwise that clip would seem to come from the future, and beat copies made before the restart that arrive after it. If the wall clock was put right in between, the clip's stamp moves along, as it would have without a restart.

## Pairing

```rust
/// The engine's side of a pairing: who we are, and where the result goes.
pub trait PairSide: Send + Sync {
    fn id(&self) -> DeviceId;
    /// None if there is no room for another device. `your_epoch` depends on who
    /// is asking. See `Members::next_epoch`.
    fn info_for(&self, peer: &DeviceId) -> Option<PairInfo>;
    /// Every proof checked out. Save the device now. False if there is no room.
    /// Waits for the disk, but not on a network thread.
    fn commit<'a>(&'a self, peer: DeviceId, info: &'a PairInfo) -> BoxFuture<'a, bool>;
}
pub struct Offer { /* secret, code, expiry, tries, used */ }
impl Offer {
    pub fn new(now_ms: u64) -> Offer;                       // boot clock, lasts two minutes
    pub fn renew(&self, now_ms: u64) -> Offer;              // a cancelled code stays cancelled, as does one after ten wrong in all
    pub fn code(&self) -> Option<String>;                   // None after three wrong codes
    pub fn link(&self, me: DeviceId, addrs: &[PathAddr], expires_unix_s: u64) -> String;
}
pub struct PairLink { pub key: DeviceId, pub addrs: Vec<PathAddr>, pub expires_unix_s: u64, /* secret */ }
// All three run over a finished `clippond-pair/1` TLS stream and return the new device.
/// None if the window closed before anybody was added.
pub(crate) async fn host_while_open(stream: server::TlsStream<BoxIo>, me: &dyn PairSide, offer: &Mutex<Offer>, clock: &dyn Clock,
    closed: &Latch) -> Option<Result<DeviceId, PairingError>>;
pub async fn join_with_link(stream: client::TlsStream<BoxIo>, me: &dyn PairSide, link: &PairLink) -> Result<DeviceId, PairingError>;
pub async fn join_with_code(stream: client::TlsStream<BoxIo>, me: &dyn PairSide, code: &str) -> Result<DeviceId, PairingError>;
```

- Both methods end the same way: the joiner's proof, the host's proof, the joiner's `Info`, the host's `Info`. With a code, two SPAKE2 messages come first.
- Neither side says its name, addresses or discovery ID before the other has proved itself. A stranger who answers in the host's place sees the joiner's key and one proof, which lets it test one guess at the code. That is one in a million for each code typed.
- The host commits before it sends its `Info`, and the joiner commits on receiving it. If that is lost the joiner sees a failure and tries again, which is harmless.
- The link is `clippond://pair?v=1&k=<key>&s=<secret>&a=<addr>,<addr>&e=<unix seconds>`, base64url without padding.
- Every proof covers a label, both public keys and the TLS exporter value (RFC 9266), so a proof can't be moved to another connection.
- **QR.** The joiner pins the key from the code, then proves it holds the secret.
- **Code.** SPAKE2 over the code, both keys and the exporter value. The joiner proves the key first. The host counts a wrong proof as a try and sends its own proof only after a right one, so a stranger learns nothing.
- Any number of exchanges may run side by side, so nobody can hold up the others by stalling. They share the three tries, and only the first to finish adds a device. The host waits 2 s at each step, and the joiner 10 s in all. Neither limits its own saving, or it could report a failure for a device that was saved. The host's saving does count towards the joiner's 10 s. Closing the window ends every exchange that has not added its device yet. One that has goes on to the end, because the window often closes for that very reason, and the joiner still waits for the host's `Info`. An offer that was used is replaced however its exchange ends. Three wrong codes cancel the code but not the QR secret. Both last two minutes and are renewed while the window stays open. After about ten wrong codes no more are shown until the user opens it again, so a window left open gives nobody guesses for ever.
- Nothing is saved until the proofs check out.

### The device list

- `epoch` goes up each time a removed device is paired again by hand. Removal beats introduction at the same epoch.
- What a device says about itself in a list is ignored, or a removed one could undo its own removal. Nor does it name its own epoch when pairing.
- Honest epochs stay tiny, so a list can't raise one above 1,000. Pairing by hand goes one higher, which beats anything a list can say. Once an attacker has pushed a device to that limit, lists no longer introduce it, and it has to be paired by hand with each device. A removal of a device we hold is always obeyed, whatever its epoch.
- At most 64 paired devices and 256 removal records. When the records are full, unknown ones are dropped, and those the user made on this device are the last to go.
- A device that is paired can still introduce or remove others. That is what lets one pairing serve them all. The notices say who did it.
- **Who brought it.** Each device remembers whose list brought another one here (`introduced_by`), and none if it was paired here by hand. That is what we saw ourselves, never what a list claims, so nobody can blame another. One device can introduce 16 others, counting those that came through devices it introduced. For that, a device's own entry also names everyone behind the one that brought it, back to the first. Removal records can be dropped or replaced, and if the chain led through them, its later links would come loose. An entry keeps at most 16 such names. Of a longer line only those still paired and the first are kept. A hostile device can still have an honest one pass its inventions on, and then the honest one gets the credit and its 16 places are used.
- `RemoveDevice { and_introduced: true }` also removes everything that is only here because of that device. A pairing the user made here by hand is not, even if a list removed it and brought it back. Only the user can end it for good, here. So a list can also bring back a device that was paired here by hand and that the user removed on another device. The notice says so. `Device.introduced` lists what `and_introduced` would remove, so the user is asked about exactly that. The removal itself still reaches every device, so the one that was removed forgets its pairings and has to be paired again.
- **Names.** No two devices are shown with the same name. Whoever had it keeps it, and the other becomes "beta (2)". Upper and lower case and spaces don't count as a difference. Letters from other alphabets that look alike do.
- **Notices** stay until the user dismisses them. Up to four of what one device added, and of what it removed, are listed. Then the newest stands for the rest in `others`. Losing a device that was paired here by hand always has a notice of its own.
- The list and the keys that TLS accepts change under one lock (`Roster`), or a device could be let in just after it was removed.

### Discovery

Anybody on the network can feed `Engine::discovered`. It takes 8 addresses for each device and remembers 64 unknown devices, dropping the oldest. A paired one is never pushed out. All of it is forgotten after ten minutes, so whoever feeds it has to repeat what is still true at least every five. `discovery/` does that with mDNS. On Android the system's `NsdManager` finds computers instead. It looks for half a minute when one may have moved, which is when the answer is needed, and the phone doesn't announce itself.

- **Our own code, on `simple-dns`, which only reads and writes packets.** `mdns-sd` joins the multicast group on every interface before it can be told not to, its cache has no limit, and it wakes every 5 s.
- **What is said.** The service is `_clippond._tcp.local.`, and both the instance and the host name are the random `discovery_id`. `v=1` is the protocol version. Name and platform (`n`, `p`) are there only while the pairing window is open. The address is the IPv4 one of the interface it is sent on, or those of `--advertise` in the same subnet, with one port. Paired devices tell each other the rest when they connect.
- **When.** Twice, a second apart, whenever any of that changes or the network does. Then in answer to a question for one of our records, by type and class, unless the asker lists that record as known. Once a second at most, and always the whole advert. A clean exit says goodbye. It asks who is there after 1, 3, 7 s and so on, then every 4 minutes, or every 40 s while a pairing window is in sight.
- **Where.** IPv4 multicast on every LAN interface that has an IPv4 address, with one socket bound to each. Never on a VPN. `LoopbackOnly` uses the loopback interface and joins nothing else. A network with only IPv6 needs a link or an address.
- **What is believed.** IPv4 addresses in the subnet they were heard on, and only from a sender in that subnet. What each sender address says is kept apart, so a lie stands beside the truth and doesn't replace it. That holds only as long as nobody forges the sender address, which UDP allows. See "What a liar can do". The limits are 2 addresses from each of 4 senders for one device, 16 unknown devices from one sender and 64 in all. When there is no room, whoever said the most loses its oldest first. Our own ID is ignored. Times to live are our own: ten minutes for an address and 100 s for a device in the nearby list. After a change of network, 5 s.
- **What is read.** 1,000 packets a second for each interface. Of those that mention us, 200 are looked into, and 20 from one sender. Nothing over 1,500 bytes or 128 records is, as names that point to names take long to read. So a flood hides others: with up to 4,000 junk packets a second devices were found within 5 s, with 10,000 they were not. We accept that.
- **The nearby list** changes twice a second at most. Names that look like a paired device's or like each other get a number, as paired ones do. Whoever was heard first keeps the plain name. If several senders give the same ID, the code is tried with the one heard first, and with the next only if that one can't be reached within 5 s. If a liar is heard first and answers, the user still sees "wrong code". A `Nearby::key` begins with `nearby/`, which no host name can contain.
- **What is dialled.** A new address starts one attempt of its own, beside any that is under way. One such attempt a second for each device, three at once, and no effect on when the saved addresses are tried again.
- **What a liar can do.** Fill the nearby list, have us dial a few addresses a second in the same subnet, and with many sender addresses push out the true one of a device until it speaks again. With a device's own address as the forged sender they can silence it: 20 packets a second use up its share, and one goodbye hides it until it speaks again. They can't connect, as TLS and pairing decide that, and saved addresses are still tried.
- **Failure.** An interface that can't be used, or a system that refuses, is tried again after 30 s, then after twice as long each time up to 4 minutes. The other interfaces and everything else go on. A list of interfaces that fails counts the same. The watcher for changes is replaced after 5 s if it breaks, and that counts as a change.
- **Left out.** Unicast answers: we answer by multicast, which every normal listener hears. Probing for conflicts: the IDs are 80 random bits.

## Control socket

`control/` serves the command line and a second launch of the app. It needs a Unix system for now.

- Each line is one JSON message. A `Request` gets one `Reply`: `"view"`, `{"do":{"cmd":"probe"}}`, `"show"`. `"watch"` and `"pair"` turn the connection into a stream of views and events. A client that falls behind on events is told how many it `missed`.
- Up to 64 clients are served at once. One that asks for nothing for 2 s is hung up on, and so is one that takes no data for 5 s. `clippond watch` connects again after that and says that it missed some news.
- `PairingWindow` counts who has the pairing window open: each connection that sent `"pair"`, and the app's own screen, which calls `hold()` and keeps the result for as long as it shows. The first opens the window, the last to go closes it, and all of them show the same link and code. A client that dies lets go too. The app must not send `StopPairing` itself, and the socket refuses both pairing commands. Someone who joins after three wrong codes gets a new code. `clippond pair` ends if the link and code go away.
- `{"open_link":"clippond://…"}` has the app ask about a pairing link, for systems that start a program once more for each link. macOS hands links to the running app, so there nobody sends it.
- `App.show` runs on one of the engine's threads and the client waits for it. It must only post a message to the main thread. It gets the link, if there is one.
- Clip content never travels here. The only exception is the pretend clipboard's, which exists only with `--fake-clipboard`.
- `ProfileLock::take` refuses a folder that holds other things, because a profile folder is made private and that could break someone's shared folder. New, empty and earlier profile folders are fine. A folder counts as an earlier profile if its `device.key` really is such a key. After a crash during the very first start there is none yet. Then it needs our empty `lock` file, and nothing beside it that we don't make.
- `ProfileLock` is a file lock, which the system releases however the process ends. Whoever holds it owns the socket, so an old socket file can be removed safely. `serve` only borrows it, so an app can go on without a socket if that fails. Dropping the `Server` hangs up on every client.
- A second launch tries the lock. If it is taken, it sends `"show"` and ends. If nobody answers, or the connection closes without an answer, the first one was quitting, so it tries the lock again for a few seconds.
- A socket path is limited to 104 bytes on macOS and 108 on Linux. For a longer one the socket goes to `/tmp/clippond-<user id>/<hash of the folder>.sock`. Both sides work that out alone, and refuse the folder unless it is private to the user. The client checks before it connects.
- `Client` blocks, so the command line needs no async runtime and starts in milliseconds.

## The macOS clipboard

macOS doesn't say when the clipboard changes, and a read can hang for as long as the app that owns the clip does. So a second program, `clippond-clipboard-helper`, does everything that touches the pasteboard, and `MacClipboard` runs it. The two halves are `src/macos/app/` and `src/macos/helper/`.

- **Which pasteboard** is an enum that the program passes in. `generalPasteboard`, the real one, is named only in `src/bin/helper.rs` behind `--general`, and `tests/real_clipboard.rs` fails if it turns up elsewhere. Tests use private ones with unique names and release them. Names that begin with `Apple ` belong to the system, and the daemon, the library and the helper each refuse them.
- **Pipes.** Each message is a length, then JSON, then the raw content. The helper sends `Ready`, is told how things stand, and from then on sends `Current`, `Changed`, `Access`, `Alive` and answers. When its input closes or its parent dies, it exits at once, even with a hung main thread.
- **Threads.** The helper's main thread does all the pasteboard work, because AppKit crashes when two threads read one pasteboard. A second thread reads orders, a third watches the parent.
- **Late answers.** A read that outlives its limit costs the helper its life. The next helper is told what was last seen, when it last looked, and which clip hangs, so it repeats nothing, misses nothing, and never asks for that clip again. If a helper dies by itself, the order is given to the next one once. A helper that is still starting is never blamed: the call fails, and it goes on starting.
- **Silence.** While it looks, the helper says something at least every other second, `Alive` if there is nothing else. It is awake for a look then anyway. After 5 s without a word it is replaced. While paused, or with the screen locked, nobody waits for it, so that nothing wakes up. One that froze then is found when looking begins again after a pause, but after a locked screen only at the next order.
- **Trust.** After five helpers in a row that did nothing useful, `access()` says `Unsupported`, and we go on trying every few seconds. From then on `Ready` is not enough. Access counts as allowed again once a helper has done some work.
- **Time limits** don't count sleep, because nobody can answer then. How old a copy is does.
- **The sink** runs on the thread that listens to the helper. It may call `set_activity`, but not `read` or `write`. If it panics, that event is lost and the next one arrives. Dropping `MacClipboard` waits for it for 2 s at most, so the app can always quit.

**How often it looks** is a pure function in `src/macos/helper/pace/`:

| State | Every |
|---|---|
| Command or a mouse button held, or within 300 ms of a click, for 3 s at most | 25 ms |
| Anything touched in the last 2 minutes, down to moving the mouse | 100 ms |
| In the last 10 minutes | 250 ms |
| Later | 1 s |
| No device connected (`Background`) | 2 s |
| Paused, screen locked or dark, or another user's session | not at all |

- A look notices input only when it happens, so what matters is how often it looks before the click. Two minutes is longer than people read without scrolling. After that, 250 ms is enough to see the mouse move before it clicks. Only Command-C as the very first thing after a longer break waits for longer.
- What the engine is told about the user, `since_input`, counts keys and clicks only. A program may well rewrite clips while somebody moves the mouse.
- A switch of apps makes it look at once. While the screen is locked it checks every 30 s whether that is still so, in case the system forgets to tell.
- The input state comes from `CGEventSource`, which needs no permission. macOS checks for Input Monitoring silently when it is asked, shows no prompt, and answers either way. There is no event tap.
- The timer is a strict dispatch timer up to 100 ms. Ordinary run loop timers fire about 8 ms late, and every copy waits for two of them.

**Settling.** The change number moves when an app clears the pasteboard, before it writes. An empty one is looked at again after 10, 25, 50, 100, 200 and 400 ms. At the very first look it is only the first three, because everybody waits for that one. One that holds nothing but formats we don't know is treated the same way, as more may follow, and is then reported as not empty. Then two looks 20 ms apart must find the same formats, for 150 ms at most. If it is still empty after all that, it is reported as empty, and every normal look checks whether something has turned up in it.

**What stays unread.** If a marker says that a clip must stay here, nothing of it is read, not even the names of its source and its clip. With Universal Clipboard any read would fetch it from the other device. Some password managers add the marker a moment after the text. So the helper looks at the names again before and after a read. A marker that comes later than that comes too late, because the clip is on its way.

**Reads that yield nothing.** If another app copies while we read, the data can be gone up to 0.3 ms before `changeCount` moves. Plain AppKit does the same. It looks as if a format were listed and empty. So the helper asks again after 5, 10, 25 and 50 ms. By then the number has moved, and the answer is `Changed`. A write that fails for the same reason waits up to 20 ms for the number, and is then `Superseded`. TIFF is asked for only if no PNG is listed, because the system makes up a TIFF that nobody offered.

**Writing.** Everything is written finished, with the clip's ID, our bundle ID as the source, and `currentHostOnly` so that Universal Clipboard doesn't pass it on as well. The item is complete before the last look at the change number, so well under a millisecond lies between that look and the write. If the number is not the expected one, the change is reported first and the answer is `Superseded`. The same happens if another app copies between our clearing and our writing, and its copy is intact. If one copies in that instant, clearing destroys its copy. `prepareForNewContents` then returns more than the old number plus one, which is how we know. We finish the write, because the alternative is an empty clipboard, count it in `covered_copies()` and say so on standard error.

**Images.** An image that comes only as TIFF is turned into PNG by a third process. If the file holds several sizes, the one with the most pixels is used. That process gives its memory back when it ends and can crash without harm. We pack the PNG ourselves with the `png` crate, because the system takes about twice as long for a photo. First with a very fast method. If that leaves less than 40 % of the raw size, it is a screen or a drawing, where that method wastes the most, and it is packed again in the ordinary way. What is rare stays with the system: other colours than RGB, floating point, pictures that lie on their side, and transparency that would be rounded. A photo of 15 megapixels takes about 0.6 s, one that the system has to do about 1.3 s, and either takes several times that on a busy computer. So it gets five times as long as a read, 10 s, and only then is it reported like an app that doesn't answer. If something newer reaches the clipboard or the user pauses meanwhile, it ends at once. A clip from another device does wait, because the engine does one thing with the clipboard at a time.

**Memory.** AppKit keeps the memory of large clips for as long as the process lives. So the helper asks to be replaced a second after its last order, once it has grown by more than 5 MB. It idles at 3.3 MB, nearly all of it AppKit's own.

**Access.** Unless the system always allows reading, the helper never reads content, reports `NeedsUser` or `Denied`, and goes on writing. For the "Fix" button, call `ask_for_access()`, which reads once in a process of its own so that macOS shows its question, or open `PRIVACY_SETTINGS`. While that screen is open, `watch_access(true)` notices the answer within a second.

The helper must lie beside the program that uses it, so in the app it goes into `Contents/MacOS`.

`src/conformance/` holds the behaviour that every backend shares. `clippond-other-app` plays the apps that copy and paste, bad manners included. It can also stand in for the helper: the same code, but with a pretended user, screen and access, read from a file. So tests can lock the screen without locking it. Its notifications go to private notification centres. `tests/cost.rs` measures delay, CPU, wakeups and memory: `cargo test --release -p clippond-clipboard --features testing --test cost -- <part>`.

## The Linux clipboard

On Wayland the desktop says when something is copied, and content comes through pipes that can be read without waiting. So there is no second program. `LinuxClipboard` in `src/linux/` has one thread, `clipboard`, which does everything and sleeps until something happens. It opens no window, so it can't take the focus.

It needs a desktop that lets programs use the clipboard in the background, through `ext-data-control-v1` or the older `wlr-data-control`. Hyprland and sway have both. GNOME has neither, and X11 is something else altogether. There `access()` says `Unsupported` with a reason for people, and `clippond daemon` prints it and ends, with 1. If the desktop goes away later, the same happens, and nothing tries to connect again, because the session is over. `thread/protocol.rs` hides which of the two is spoken. Of several seats the first is used, and text that is only highlighted is ignored.

- **Which display** is an enum, as on the Mac. For the clipboard, the user's own is looked up in `display.rs` only, and `tests/real_clipboard.rs` fails if anything new does that. A private one is named by the full path of its socket. It is refused if it lies in the user's runtime folder or is the user's own by another name, links included, except in the private desktop described below.
- **Waiting.** The thread waits for the desktop, for orders and for all pipes at once. Whatever needs an answer from the desktop goes into a queue of steps, and the desktop answers in order. So an app that never hands over its data holds up neither a write nor the next event nor a paste somewhere else. The engine still does one thing at a time, so a clip from another device waits up to 2 s for a read that is stuck.
- **Generations** are counted by us, one for each time the desktop says that the clipboard has changed. Nobody says when the user last pressed a key, so `since_input` is `None`, and the guard against programs that rewrite each other's clips has only the time to go by. Three copies within a second of receiving a clip, in 10 s, look like such a program even if a person made them.
- **Before a copy is reported**, two small things may be read, for 1 s at most: the password hint and the ID of a clip of ours. `x-kde-passwordManagerHint` keeps a clip here unless it holds `public`. An app that says nothing clear, or not in time, or offers two spellings of it, may well hold a password. If the names of a copy take more than 64 KB, all of it counts as something unknown, because the one left out could be the hint.
- **Files or links.** Browsers and file managers both use `text/uri-list`. So up to 64 KB of it are read as well. One web address is a link. Several are nothing that we can send. If there is a file in it, or it can't be read, it stays here as files.
- **Reading** has one time limit for everything. At the end the desktop is asked once more, so what is returned was still on the clipboard. Otherwise the answer is `Changed`. Text comes in whichever of five names the app offers, the best first, and images only as PNG.
- **Writing** asks the desktop first, so that every earlier copy is known, and answers `Superseded` if there was one. If the answer takes more than 2 s, the clip is given up, or it could later replace something newer. Then it offers the clip and waits until the desktop confirms. A copy made in the instant between is covered. We notice, because its event comes before ours, and say so on standard error.
- **A pause** takes back the writes that still wait for the desktop. When it ends, the desktop is asked once more before anything is watched. So what was copied during the pause never passes for a new copy, however late the desktop tells of it.
- **Pasting.** Each app that pastes gets a pipe of its own with its own progress, and the content is never copied for it. At most 64 go on at once. One more gets nothing if it is larger than 4 KB, and one that takes nothing for 60 s is dropped. The pipes are made 1 MB large if the system allows it.
- **Our clip lives as long as we do.** Wayland asks the program that copied something for the data at each paste. When that program ends, the clipboard is empty, unless a clipboard manager steps in. This goes for our clips and for those of other apps.
- **The sink** runs on that same thread, which also serves pastes. So it has to be quick, and it must not call `read` or `write`.

**Tests** need a desktop for each clipboard. `scripts/private-desktop.sh` starts one that nobody can see, in a space without the user's sockets, screens, keyboards and network. A test that needs one runs itself again in there, so `cargo test` works from any terminal. If `bwrap`, `sway` or `dbus-run-session` is missing, the script says so and those tests count as skipped. Inside, every test starts another such desktop for a clipboard of its own. `DESKTOP=hyprland` uses Hyprland in place of sway.

## The macOS app
## The app

`clippond-desktop` runs the engine in its own process, on two threads beside the main one. Everything that happens to the app becomes a message, and one task on the main thread takes them in order. AppKit calls back into GPUI at any moment, also from calls that we make, so that task holds no borrow of GPUI while it talks to AppKit.

| Module | Job |
|---|---|
| `app/` | Takes every message in order, and has the popup shown and hidden |
| `engine_host/` | Runs the engine inside the app and carries its news to the main thread |
| `popup/` | What the popup knows and does, with a file for each page |
| `controls/`, `field/` | Buttons, text and icons, and the text field |
| `updates/` | Looks for new versions and has them put in place at a good moment. See [Updates](#updates) |
| `words/` | Everything the app says |
| `mac/`, `linux/` | What only one system has, under the same names. The rest calls it `platform` |
| `system.rs`, `quitting.rs` | The system behind a trait, and the one way out |

**What both must offer:** `application`, `open` and `NAME` in `mod.rs`, `window::{PopupWindow, Anchor}`, `icon::{MenuBarIcon, MenuBarEvent, uptime}`, `clipboard::start`, `login::{RealSystem, launched_at_login}`, `update::{RealOutside, system_version}`, `power::{on_sleep, on_battery}`, `process::{prepare, hurry_this_thread, QUIT_THE_OTHER}` and `measure::{mark, run}`. Shared code never asks which system it is on, except for words, keys and the shape of the popup.

What follows holds for both, unless it names something of macOS. [The app on Linux](#the-app-on-linux) says what is different there.

- **Icon.** An `NSStatusItem` of our own. `tray-icon` puts its own view over the button, so a press by VoiceOver never arrives, and it gives the icon's place in the pixels of one screen only. 
- **Popup.** A GPUI window made hidden at launch and never closed. Each opening lays it out first, asks for its height, places it, and has AppKit draw it in the transaction that brings it up. So no old picture is seen. It appears at once, as menus do, and fades only when it closes. Escape closes it without the fade, because until it is gone it still has the keyboard, and what is typed next belongs to the app behind it. It is never higher than the screen: the title and the last row stay, and the middle scrolls.
- **Focus.** GPUI drops the focus when its control disappears, and then no key works. `Controls` in `controls/mod.rs` keeps the order of all controls, and from one "Dismiss" the focus goes to the next. From anything else it goes to the popup itself, because whoever has just pressed Return may press it again, and nothing should change by that. Every control has to be made with a `Control` from there. It gets its action with `on_press` and not `on_click`: GPUI turns a press by a screen reader into a click at the middle of the control, which would hit something else if the control is scrolled out of sight.
- **Closing by the icon.** A click on the icon takes the focus away first, which closes the popup, and is reported second. A click no later than the last loss of focus is therefore ignored.
- **Pairing window.** The popup holds the core's `PairingWindow` only while the code can be seen. The exception is "Copy link". Whoever sends the link to another computer leaves the popup for that, so from the click on the window stays open until that link expires or a device has been paired. The two minutes go by the wall clock, as timers stop while the Mac sleeps.
- **First run.** Open, pair, copy something. After pairing the popup shows "Paired with X" and waits, also if it was closed at that moment. The tick follows the engine's events `Written` and `Confirmed`, which mean that a clip is on the clipboard here or there. Having the content is not enough. They are used because the view shows only how things stand and may skip the clip in question. Once there it stays. Until then the page says what is in the way: access, a pause, a refused clip, no connection. It survives closing the popup, as people leave it to copy something. "Open at login" is a switch there. The popup opens by itself only while nothing is paired.
- **macOS itself** is behind the `System` trait in `system.rs`: login items, System Settings and permission for the clipboard. `RealSystem` exists only in a run with `ClipboardChoice::Real`. Any other run gets `FakeSystem`, so no test can change the login items of a Mac.
- **Open at login** is `SMAppService.mainApp`. Its state is read whenever a page shows it and never stored. The switch works only from an Applications folder, because macOS remembers where the app was. A login launch is told by `keyAELaunchedAsLogInItem` in the launch event, and the popup stays shut then. That this mark also comes with `SMAppService.mainApp` is not documented. If it didn't, the popup would open at login for someone who has paired nothing yet, and for nobody else.
- **Links.** Any web page can open a `clippond://pair?…` link, so one from outside only asks, and never interrupts. One that can't be read is dropped without a trace. While something is typed, asked, shown to be typed in elsewhere or under way, the newest link waits until that page is finished. The page names every address the link leads to, those on the internet first. What the link itself calls them doesn't count. "Pair" works a second after the page has come up, and shows that. Its ID, like that of "Remove", is new with each visit, so a press counts only if it began on that very button.
- **Sleep.** macOS waits for whoever handles `NSWorkspaceWillSleepNotification`. The handler has another thread run `Engine::go_to_sleep`, which ends when every device has hung up, and waits a second for it by its own clock. So nothing in the engine can hold up the Mac for longer. Power comes from `IOPSNotificationCreateRunLoopSource` and Low Power Mode, only in real runs, so that no measurement depends on a charger. The engine watches the network itself, and the clipboard helper the lock screen and the user's session.
- **Local network.** Without the permission, macOS answers a multicast with `EHOSTUNREACH` at once, the first time even before the user has been asked. On an interface that works, a group is never out of reach otherwise. Whether it has asked already nobody can tell, so what the popup says is true either way. When that is so on every interface, `View.network_refused` is set, and the popup says so unless some device is connected. Discovery tries again every 5 s.
- **Memory.** macOS keeps the freed blocks of large clips, 30 MB after a few images. `MallocLargeCache=0` stops that and costs no measurable speed. The allocator reads it before `main`, so it is in Info.plist, and a start from a terminal replaces itself once with the variable set. `malloc_zone_pressure_relief` made no difference.
- **App Nap** is off while the app runs. It would slow the timers of an app with no window, and syncing depends on them.
- **Quitting.** All ways lead through `quitting.rs`. The first to ask starts a clock that ends the process after 950 ms, whatever hangs. The popup, the menu and macOS itself, at logout for example, end in GPUI's quit hook on the main thread. It tells the engine to stop and waits for its goodbye, 800 ms at most. After a signal or a `shutdown` over the socket the engine stops first and then calls the main thread. If all that takes more than 400 ms, stderr says which step took how long.
- **Copying and pasting by hand** goes through `ByHand` in `clippond-clipboard`, and so through the helper and its time limit. GPUI's own clipboard is always the real one and is read on the main thread, where an app that doesn't answer would freeze ours. `tests/clipboard.rs` keeps it out. What is copied from a text field or by "Copy link" is marked as concealed, so it isn't synced and clipboard histories leave it out.
- **Colours** come from macOS through `mac/colours.rs`. Distances and sizes are in `theme.rs`.

The app takes the options of `clippond daemon`. As soon as there is any option, one of them has to name the clipboard: `--fake-clipboard`, `--pasteboard <name>` or `--real-clipboard`. `--no-window` is what `CLIPPOND_DAEMON_ARGS` needs. `--measure` times the popup by itself, and `--by-accessibility` lets a test work it, unseen, by what a screen reader would get.

**Names in sentences** go through `quoted` and `sentence` in `words/mod.rs`. They add the marks that keep a name written from right to left from turning the sentence around.

`scripts/bundle-macos.sh` makes `dist/Clippond.app`, signed with the hardened runtime and without entitlements, so macOS ignores `DYLD_` variables. It builds in `/tmp/clippond-build-<user id>` with remapped paths, because the build path would otherwise be in the program. Apple's shader compiler notes the build folder, and no flag prevents that.

`scripts/test-macos.sh` runs everything a release has to pass against that app, and says for each part how it went, how long it took and how busy the Mac was.

**The licences of the libraries** come with the app, and Settings opens them. Both packaging scripts have `scripts/licences.sh` collect them from the sources that Cargo builds, so the file always fits the program. If a library has no licence text, packaging stops until somebody has found it. The texts found so far are in `scripts/licences/`.

**How fast the popup opens** depends on the display, as most of the time is spent waiting for its next refreshes. The app itself needs about 3 ms. `--measure` prints the refresh rate beside the times. A time without it says nothing.

## The app on Linux

- **Popup.** Wayland has no way to hide a window, and no program can say where one goes. So each opening makes a new layer over the desktop, with `wlr-layer-shell`, and closing removes it. The popup itself, a GPUI entity, stays. That is why everything in `popup/` that may happen while it is closed takes no window, and `Popup::attach` ties it to a new one.
- **The layer covers the whole screen** below the bar, and is clear apart from the popup in its upper right corner. A click beside the popup closes it, as with any menu. A layer the size of the popup would lose the keyboard on Hyprland as soon as the mouse left it. `sheet.rs` draws it.
- **Rehearsal.** The first picture needs the graphics driver, the fonts and the shaders, which took up to 150 ms. So the app draws the popup once at launch, for 50 ms, behind all windows and too faint to see.
- **The keyboard.** Some desktops give it to a new layer, take it back and give it again. A loss in the first 0.3 s therefore counts only if it still lasts at the end of them.
- **Icon.** `ksni` offers it to the bar as a `StatusNotifierItem`. The bar doesn't tell where it draws the icon, so the popup is always in the corner. Without a bar the app waits for one, and opening Clippond again brings up the popup.
- **Links and a second start.** The desktop starts the program again with the link. It hands over the link or `"show"` through the control socket and ends. With `--at-login` it only sees whether the other one answers, as nobody has asked for the popup.
- **Firewall.** Omarchy has ufw on from the start, and then no phone can scan its way in. Only root may ask ufw what it lets in, but its files say it, and on Arch anyone may read them. So `firewall.rs` looks there each time the code comes up. If nothing lets others in to our port, the page says so, with the command to run. Where the rules can't be read, it says so only until something is paired. The app never changes a firewall itself.
- **Look.** Light or dark, accent, contrast and font come from the desktop's portal, now and whenever they change. GPUI draws a font that has all its weights in one file with only the first of them, and Adwaita Sans is such a font. Headings would not stand out. So if the desktop's font has no bold face of its own, the first of a short list that does is used.
- **Open at login** is an entry in the autostart folder, with `--at-login` in it. It counts as on only if it opens this very program and nothing in it says that it is off. Large desktops read that folder themselves, and elsewhere systemd does if `xdg-desktop-autostart.target` is active. If neither is so, the settings say that this desktop opens nothing by itself. `systemctl` may be slow, so it is asked in the background.
- **Sleep and battery** come from logind and UPower. The app holds a `delay` lock and lets go once the other devices know. Without the two services nothing breaks. The engine then notices sleep by itself, a little later.
- **NVIDIA.** Looking for a graphics card loads the driver of each one, and wakes a card that laptops keep off. So `desktop.rs` asks which card the desktop draws with, and if that isn't NVIDIA's, `process.rs` keeps its Vulkan driver out, and the card is never opened. Its EGL library is still loaded, for about 7 MB of memory. Apps that Clippond opens may use every card.
- **Desktops that won't do.** `process.rs` looks for the layer and for one of the two clipboard protocols before anything else starts. If something is missing, as on GNOME and X11, the app says so in a notification and on the terminal, and ends.
- **Memory.** glibc keeps freed blocks of the size of an image, which was up to 60 MB after five of them. `process.rs` has it give back whatever is above 1 MB at once. A 10 MB image takes about 4 ms longer for it.
- **One dependency is held back.** `blocking` 1.7.0 keeps its idle threads for ever and wakes each of them twice a second. `Cargo.lock` has 1.6.2, which doubled the time between wakeups.

`tests/linux_desktop.rs` runs the real program in a private desktop, with a bar and a logind of its own. `scripts/package-arch.sh` makes a package for Arch Linux and Omarchy.

## The Android app

Kotlin shows the screens and speaks to Android, and the engine is the same one. `clippond-android` makes it available to Kotlin through UniFFI. Where things are is in `android/AGENTS.md`; this is why.

**Staying connected.** A foreground service keeps the process alive. With the screen off the engine sleeps: it says goodbye, and the others show the phone as asleep. A phone can't paste while it is locked, and an open connection would wake its radio every few seconds. Waking takes one reconnect.

**Moving between pages.** Every page, pairing included, goes through `Pages` in `ui`, so that all move alike: a new one slides in over the old one, and going back slides it out again under the finger. It counts as going back if the new stack is the beginning of the old one, also if somebody turns around halfway. A page takes no touches while it moves, or the second of two quick taps would hit the next one. The camera starts once its page stands still, because starting it takes longer than a frame, and Android's question about it waits as well.

**The clipboard.** Android lets an app read it only while its window has the focus, but lets it write at any time. The one exception is the keyboard in use, which may read it always and is told of every copy. So a copy on another device arrives by itself, and a copy on the phone needs a tap, unless Clippond's own keyboard is in use. Android also doesn't say when it clears the clipboard after an hour. So `Clipboard::sees_copies` is false there, and a clip is written even if the last one had the same content. Without the keyboard, a copy on the phone that nobody has sent can be replaced by one from another device, because no device knows of it.

**One tap.** The tile, the share sheet and the text menu each open an activity that can't be seen. It gets the focus, reads, says what became of the clip, and is gone.

### The keyboard

It is a part of the app and not an app of its own, because the right to read the clipboard belongs to the app whose keyboard is in use. Android keeps that app's process alive as well. Everything below is in `android/app/src/main/kotlin/app/clippond/keyboard`.

**Copies.** `CopyWatcher` listens for as long as the keyboard service runs, whether the keyboard shows or not. A copy goes to the engine through `Clippond.copied`, and into the history. The engine's marker on a clip that came from another device keeps it from going round in circles. What an app marks as sensitive goes nowhere. A picture is opened at once, since the next copy ends our right to read it, but converted one at a time, and dropped if something newer was copied meanwhile. Copies reach the engine one after the other, as the last one it hears of is the newest for all devices. What the user wants is noted when Android first tells of a copy, since reading comes later and Android may tell of the same copy again. Whether to send is asked once more right before. Turning sending off also stops what still waits, even if it is on again by then. One watcher serves every run of the service, or a slow picture from before a change of keyboards could overtake a newer copy. An old clip that a panel puts on the clipboard, because a field took no picture, is no copy and stays here. What was on the clipboard before the keyboard started is kept but not sent, as nobody expects an old copy to go out. If it is older than the last time the history was erased, it isn't kept either.

**Typing.** `Fingers` turns touches into keys, words drawn over the keys, or sliding on the space bar. It gets every touch as it comes. Otherwise Android waits for the next frame and guesses where the finger will be by then, and at the end of a drawn word that was sometimes the next key. `Typist` turns keys into text. It decides in plain code against the `Editor` interface, so tests can run it without Android. A word stays "composing" in the field until it is finished, so that a suggestion or a correction can replace it. The field may change behind our back: `ConnectionEditor` remembers where the cursor should be, and anything else that Android reports means that somebody else moved it. Then the typist lets go of the word and starts anew. Some apps take each letter as finished, and would get the whole word again with the next one. Once that shows, in the text or by where the app says its cursor is, letters go straight in. An app may do this only with a word that is taken up again, so that is checked anew each time. Terminals get keys and no text.

**Moving the cursor.** Hold the space bar until the keys dim, then slide. Steps count from where the finger is when the hold begins, so nothing jumps, and each is one character. A slide that stays quick for some way goes up to three times as far. Lifting without a slide types nothing. But if another finger comes down first, that thumb was only slow, and it counts as a space. `Typist` takes up a word again only once the finger is up, because doing so at every step would make the app redraw it each time. Up and down do nothing: only the arrow keys can move by lines, and at the first or last line they would leave the field in some apps. The languages are on the globe key next to space, and TalkBack still gets them from a long press on space.

**Words.** Guessing runs on a thread of its own and the answer comes when it comes, so a letter never waits for it. Only a space waits for a correction, for 60 ms at most. The word lists are mapped into memory from the APK and not loaded. Where they come from is in `android/words/README.md`. The bar shows a correction as soon as it is found, also to somebody who turned suggestions off. For a space right after the last letter it can come too late to be seen, so what counts is that one tap on delete takes it back. A word that was put back is not corrected again.

**Drawing.** All keys are one view that draws on a canvas, because the same keys in Compose took almost twice the processor time for the same taps. A touch redraws only the key under it. The window reaches the bottom of the screen on every Android, and the keys end above Android's own buttons. When it first opens, Android tells the height of those buttons only after it has settled the height of the window, so the keyboard asks for one more layout then. The panels for clips, emoji and stickers and all settings are in Compose, which starts only when one opens.

**Themes.** A theme is data: the colours and the form of the keys, saved with the other settings. Our own and those people make are the same thing, so everything can be changed in all of them. A ready-made theme keeps letters at a contrast of at least 7 to 1 on their key and hints at 4.5 to 1. People may choose any colours, and the editor offers to repair what is hard to read. What isn't on a key needs more care: a theme counts on borders around its keys and nothing behind them. `onKeys` works out the colours of the keys without borders or over a photo, where a key is as solid as its letters need, and `onBackground` those of the bar and the panels. Letters without borders over a photo depend on the photo and on how much it is dimmed. All of this is worked out once, when the keyboard is made, so typing doesn't wait for it. A change makes the keyboard anew, except a new name, as it may be typed with this very keyboard.

**What is remembered.** Learned words, clips, stickers and recent emoji are in the app's private storage, and are left out of backups and of transfers to a new phone. In a password field, in a field that asks for that, and in private mode, nothing is learned, and no learned words, recent emoji or used stickers show. A learned word is still not taken for a mistake there, and shortcuts work, as they are settings. `Learning` passes on only words that were typed in this field while learning was allowed, so a private word isn't learned later as the one before another. The code of the keyboard has no way to send anything but copies, which go through the one function above. Copy and Cut do nothing in a password field: the app would hand out dots, and the last letter for as long as it can be seen. A clip that is deleted from the history is no longer offered above the keys either, though Android's own clipboard still has it.

**Locked phones.** Right after a restart, the keyboard has to type the password that unlocks the phone, and Android can't read the app's normal storage until then. So the service is `directBootAware`, the settings live in storage that can be read early, and everything private waits for the first unlock. On a phone that is locked later, there are no suggestions, clips or stickers, as whoever holds it may be a stranger.

**Being the keyboard in use.** Android has no reliable answer to whether we are: HyperOS 3 can name another one. That our service runs is proof, since Android runs only the keyboard in use. A phone's update may switch back to the maker's keyboard, and the app then says so and offers the way back.

## Updates

**Who is asked.** `update.json` at the newest release on GitHub, which `releases/latest/download/` leads to, whatever its tag is called. It is a plain file, so GitHub's limits for its API don't matter. Looking and installing by itself are both on from the start, because most people never open the settings, and an app that nobody looks after should still get its repairs. Each has a switch, and beside the first it says what GitHub sees. The app looks a few minutes after its start and then once a day at a random time, so that not all ask at once. When it can't reach GitHub, it tries again after an hour. Once a request is out, GitHub counts as asked, also if it stays silent or leads to a server that can't be reached. The request says "Clippond" and no more: no version, no ID, no model of a phone. Only the address of a download names the new version and the system. The core has no part in this and still talks to nobody but the user's devices.

**What is believed.** The file holds a text and signatures of it, made with ed25519. The public keys are in the program. The text names one version, its notes, and for each system the address, size and SHA-256 of a file, and the oldest system it runs on. An address counts only below our own releases. A file that says less than the newest version seen before is refused, so nobody can offer an old version with a known fault. There is no way to take a release back, only a newer one. What was fetched is kept as it came and checked again each time it is read. If its key is no longer one of ours, it is forgotten, and with it the version that it named. So a stolen key can hold back updates only until a version with new keys is installed by hand.

**Paired devices** say their version in the greeting, and it is shown on their page. Nothing follows from it. A device that made one up could otherwise have us ask GitHub as often as it likes.

**What was skipped** doesn't install by itself any more, and neither does what didn't start or couldn't be put in place on a Mac. "Check now" still offers it, and then it takes a press on "Update". Otherwise a version that doesn't start would come back every day.

**A good moment.** The app goes away for a second, so by itself it does that only if no clip is on its way, nothing was copied for five minutes, nobody pairs, and the popup is shut. After a click it waits only for clips on their way. One that makes no progress for five seconds doesn't count, and after ten minutes without a break none does. Otherwise a paired device could put off every update by announcing one clip after the other.

**macOS.** The app unpacks the new version beside its profile and checks that it meets the requirement by which macOS knows the running one. So the new version keeps what the old one was allowed. That is why every release has to be signed with the same certificate, which is our own and costs nothing, and why an ad hoc build doesn't offer to update itself. Neither does an app on another volume than its profile, because there the two can't change places in one step. The app can't replace itself while it runs. So it starts its own program once more as a process that waits for the lock on the profile, has the two versions change places in one step, opens the new one and watches it. The app keeps the name that the user gave it. Anybody can start that process, so it replaces only the app that it belongs to itself, and right before that it checks again that the new one has our signature and is newer. The new version removes `installing` from `updates.json` once it has run for five seconds. If it ends before that, or doesn't appear within 20 seconds, the two change places again and the old one says so. Before that the old one is checked too, as it lay where any program of the user could change it. One that hangs is left alone, because ending it could cost a clip. Whenever the computer goes dark, there is a whole app in its place.

**Linux.** pacman puts the files in place, and the app never does. It notices that its own program has been replaced, waits until pacman is done and for a good moment, and starts the new one in the same process. On Wayland a clip leaves the clipboard with the program that offers it, so a clip from another device also counts as a reason to wait. `scripts/package-arch.sh` makes the two lists that turn a release into a repository for pacman.

**Android.** `Updater` does the work and `UpdateJobs` has Android choose the moment: any network to look, Wi-Fi to fetch, a phone that rests to install. The last two only if updates install by themselves and Android lets the app install others. That permission is asked for with the first press on "Update", and until then a quiet notification says that there is a new version. Without the two the file is fetched once somebody presses "Update". A job that runs isn't planned anew, because Android would end it for that. Copying the file to Android takes a while, so the screen and the clips are looked at once more right before the last step. Android checks the signature again, ends the app and puts the new version in place, or leaves the old one. It keeps the chosen keyboard as long as `KeyboardService` keeps its name. `BootReceiver` then starts the service again. Android may want to ask the user, which only works while they are looking. Android 16 does so if another app has claimed the updates of this one, and else not even the first time. If it asks at another time, the installation is taken back, and a quiet notification says that there is a new version.

**A release** has all files or doesn't happen. `scripts/release.sh` signs, checks everything as the devices would, down to the keys inside each program and whether each file is signed like the one in the last release, uploads a draft, compares it, and only then makes it public. Without the lists for pacman, `pacman -Syu` would fail for everybody who has our repository. The keys are in `~/.config/clippond` on the computer that signs:

| Key | If it is lost | If somebody else has it |
|---|---|---|
| `updates.key` | Sign with `updates-spare.key`, which the apps believe as well, and put a new one into the next version | With our GitHub account as well, they could name a file or a version that doesn't exist, and so hold back updates. To have a program installed they would also need the key of the app |
| `updates-spare.key` | Put a new one into the next version | The same |
| `macos-signing.pem` | The Mac app can't update itself any more. Everybody has to install the next version by hand and allow it again | They could make an app that macOS takes for ours |
| `packages.key` | Everybody on Arch has to add a new key by hand | They could make a package that those systems accept |
| Android's | Nobody can update without installing anew | They could make an app that replaces ours |

**Tests** never ask GitHub. A run with a pretend clipboard has no updates at all, unless it was built with `CLIPPOND_TEST_UPDATES="<address> <public key>"` for that very test. `scripts/test-update.sh` replaces a running app, `android/e2e/run.py update` does that on an emulator, `scripts/test-release.sh` publishes to a pretend GitHub and updates from it with pacman, `scripts/test-release-phone.sh` has the release script look at good and bad APKs, and the scenario `other-version` in `scripts/e2e.sh` takes the program of an older release.

## Testing whole processes

`scripts/e2e.sh` builds the release program and drives real daemons over the command line and the control socket. Traffic goes through `clippond-test-proxy`, which is `testing/shaper.rs` over real TCP. `CLIPPOND_BIN` points it at another build, and `CLIPPOND_RESULTS` writes the results as JSON. All variables are listed in `crates/clippond/tests/e2e/main.rs`. On Linux all of it runs in a private desktop.

The faults are judged by the `View` and by `clippond status`, because those are what people see. Whether speed is judged depends on what the program under test says about its own build.

The same scenarios can run against the desktop app. `CLIPPOND_DAEMON` names its program and `CLIPPOND_DAEMON_ARGS` holds any arguments of its own, which come first. For each device it is then started as

`<program> <its own arguments> --profile <folder> --name <name> --bind 127.0.0.1 --no-mdns --fake-clipboard --port <port> [--advertise <address>]... [--mdns loopback]`

and must do this:

- Accept those options with the meaning they have for `clippond daemon`, where a later `--mdns` wins over an earlier `--no-mdns`, use the pretend clipboard, and open no window, not even for `"show"`.
- Accept `--pasteboard <name> --clipboard-every-ms <n>` in place of `--fake-clipboard`, for the scenarios whose names begin with `pasteboard-` and for `copied-while-off`. Then there is no `App.fake`. The helper is looked for beside that program. On Linux the name is the path of a socket, and the second option is left out.
- Serve the control socket in that folder from the same process, with `App.fake` set, within 10 s.
- Exit with 0 within 1 s of SIGTERM, SIGINT, SIGHUP or `Shutdown`, having said goodbye to the other devices.
- When started a second time with the same folder, exit within 5 s and leave the first one alone.
- Print nothing that matters. Its output is thrown away.

The command line still comes from `CLIPPOND_BIN`.

## Files in a profile folder

`device.key` (0600), `devices.json`, `settings.json`, `last-clip.json`, `updates.json`, `control.sock`, `lock`, and the folder `update` while a new version is prepared. No clip content is written anywhere. `last-clip.json` holds the random ID, the stamp and the time of the last clip we put on the clipboard, and no hash of it.

A file is written only when it changes. What devices say about themselves is saved once a minute at most, and when the app quits. `last-clip.json` is written as soon as the clip changes, on another thread and without waiting for the disk. It only matters if we crash, as the clipboard doesn't outlive the computer either.

That is why its errors are not reported. If it can't be read or written, nothing stops and nobody is told. After the next start our own marker on the clipboard then says no more than that the clip came from us at an unknown time, so anything may replace it. The next change writes the file again.

A damaged `device.key` stops the engine from starting, and the app says which file it is and what to do. A new key would make this another device, and the paired ones would wait for the old one without a word. For every other file: a missing one means defaults. A damaged one is copied to `.damaged`, and its replacement is on disk before the engine starts, so that a crash can't leave a missing file behind. Damaged settings come back paused, as do settings that don't say whether they are paused. So sharing never resumes by itself. Any other failure to read stops the engine from starting, because saving later would destroy a file that may be fine.

If the disk refuses a save, the change stays in force, a `NotSaved` notice says that a restart would lose it, and the engine tries again every 5 s. A device that learns it was removed forgets its pairings but keeps its records of other removed devices, so that pairing again can't bring those back.

A damaged `updates.json` counts as missing, so both switches for updates are on again. If the disk doesn't take a change, the app tries again later.

The key lives in a file for now. macOS ties a Keychain item to the app's signature, and an ad hoc build has a new one each time.
