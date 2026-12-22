# Networking, pairing and sync protocol

Researched 25 December 2026. The owner's priority is user experience and performance, so those decide every trade-off here.

How to read the evidence tags:

- **[verified]** I ran it or measured it on the owner's Mac (Apple M5, Rust 1.100.1).
- **[read]** I read it in the linked source, or in source code.
- **[assumed]** General knowledge or a design target. Test it before relying on it.

## The decision

| Question | Choice |
| - | - |
| Baseline | Direct connections between the user's own devices, over the LAN or any private network that gives devices an IP address. Tailscale is the one we test and document. |
| Transport | TLS 1.3 over TCP, `rustls` 0.23.49 with `tokio-rustls` 0.26.6. Separate connections for clips and for images. |
| Finding devices | mDNS on the LAN, plus every device telling its peers all of its addresses, including its Tailscale one. |
| Pairing | Phone: scan one QR code. Computer: click its name, type six digits. Every later device: nothing extra, because paired devices introduce each other. |
| Optional cross-network path | iroh 1.7.0 with relays, off by default and labelled experimental. Costs us nothing, but depends on a free third-party service that its operator limits to development and hobby use. |

Three findings shaped this:

1. **Transport choice doesn't affect text speed.** TCP, quinn and iroh all delivered and confirmed a 100-byte clip in 0.08 to 0.16 ms at the median on loopback. Noticing the copy and crossing Wi-Fi take most of the time.
2. **iroh is the best cross-network option, but the wrong always-on baseline today.** It has a fixed 5-second heartbeat that hurts phone batteries, and open bugs in path choice and reconnecting.
3. **A successful send proves nothing.** All three transports reported success when writing to a frozen peer. Only a reply from the other app can justify "Connected" or "Received".

## 1. Connecting without a server of ours

### Comparison

| Option | Works across networks? | Cost to us | Who sees what | Reliability | Phone battery |
| - | - | - | - | - | - |
| mDNS on the LAN | No | None | Anyone on that LAN sees the advert | Good at home. Guest Wi-Fi and "client isolation" often block it [assumed] | Fine if it only runs while searching |
| Typed IP or hostname | Only if routable | None | Nobody extra | Good until the address changes | None |
| **Tailscale** | Yes | None. User needs an account | Tailscale sees device list, IPs and timing. Its relays carry encrypted traffic only | Best of the cross-network options | Known open problem, see below |
| Headscale | Yes | None. User runs a server | User's own server | Depends on the user | Same client as Tailscale |
| NetBird, ZeroTier | Yes | None. User needs an account | The provider, as with Tailscale | Good [assumed] | Not measured |
| Plain WireGuard | Yes | None. User configures it | Nobody extra | Good once set up | Low [assumed] |
| **iroh with n0's public relays** | Yes, without an account | None | n0 sees IPs, device keys, timing and sizes, not content | No uptime promise | Poor when idle, see below |
| iroh with the user's own relay | Yes | None. User runs a server | User's own server | Depends on the user | Same as above |
| libp2p public DHT and relays | Partly | None | Unknown DHT nodes and relay hosts | Poor for this use | Poor [assumed] |
| WebRTC with public STUN | Partly | None | STUN host sees IPs. A signalling service sees more | Fails on strict networks without a paid TURN relay [assumed] | Medium [assumed] |
| Syncthing's relays | Yes | None | Volunteer relay sees IPs, device ID and traffic volume | Built for Syncthing users | Not assessed |
| Nostr relays or public MQTT | Yes, for small messages | None | Broker sees IPs and timing, and stores or forwards encrypted blobs | No promises | Poor. Needs an open connection |
| Bluetooth LE | No, nearby only | None | Nearby radios see adverts | Varies by phone [assumed] | Good for presence |
| Wi-Fi Direct, Wi-Fi Aware | No, nearby only | None | Nearby radios | Patchy support, no macOS equivalent [assumed] | High in use [assumed] |
| Phone hotspot | No, it is just a LAN | None | Nobody extra | Good | High, but the user chose it |
| User's own cloud folder | Yes | None | Storage provider sees timing and sizes if we encrypt | Works, but slow | Poor if polling |

### Why the others lost

- **libp2p.** The default relay limits in [go-libp2p](https://github.com/libp2p/go-libp2p/blob/master/p2p/protocol/circuitv2/relay/resources.go) are 128 KB per direction and 2 minutes per connection [read]. One screenshot exceeds that.
- **Syncthing relays.** The [docs](https://docs.syncthing.net/users/relaying.html) describe a public pool for Syncthing devices. I found no permission for other apps to use it, so we shouldn't [read].
- **Public MQTT.** HiveMQ says its shared broker is "[not intended for private or production data](https://www.hivemq.com/mqtt/public-mqtt-broker/)". On test.mosquitto.org, [unauthenticated clients can publish to every topic and subscribe to nearly all of them](https://test.mosquitto.org/) [read].
- **Nostr.** Relays may [limit connections](https://github.com/nostr-protocol/nips/blob/master/01.md), [cap message size or require payment](https://github.com/nostr-protocol/nips/blob/master/11.md) [read]. It could carry signalling, but iroh already does that job.
- **Bluetooth LE.** iroh's docs estimate [about 100 kbps per connection](https://docs.iroh.computer/transports/bluetooth) [read]. A 2 MB screenshot would take over 2.5 minutes. The iroh BLE crate is also experimental and AGPL.
- **Cloud folders.** Sync clients batch their work, so delivery takes seconds or longer [assumed]. That fails "instant".
- **Google push (FCM).** It wakes a sleeping phone properly, but sending needs server credentials [assumed]. That means a backend.

### Tailscale details

**Cost.** The Personal plan is [free, with up to 6 users and unlimited user devices](https://tailscale.com/pricing) [read].

**We need less integration than expected.** Once two devices have paired, each sends the other its full address list. A phone therefore learns the Mac's `100.x` address without asking Tailscale. The same code covers Headscale, NetBird, ZeroTier and WireGuard.

**Finding peers for first-time pairing away from the LAN:**

- **On desktops, run `tailscale status --json`.** On this Mac it took 0.2 s and returned `Online`, `OS`, `UserID`, `DNSName`, `TailscaleIPs` and `CurAddr` for each peer [verified]. Filter to online peers with the same `UserID`, then try our port on each.
- **On macOS, don't read Tailscale's local API token.** In the installed version 1.104.7, `/Library/Tailscale` holds one `sameuserproof` token file, readable by admins [verified]. That token grants write access. A read-only token exists in [Tailscale's current source](https://github.com/tailscale/tailscale/blob/main/safesocket/safesocket_darwin.go), but the installed version has no such file [read, verified].
- **The Mac App Store build is harder to query.** Its command line tool finds the token by running `lsof` as the same user [read]. If Clip Sync is itself sandboxed, expect this to fail [assumed]. The [Standalone build is the one Tailscale recommends](https://tailscale.com/kb/1065/macos-variants) [read].
- **On Android, I found no API for other apps to list peers** [assumed]. The QR code and address exchange make one unnecessary.

**MagicDNS** is optional. Store the numeric address as the main route and the DNS name as a backup, because Android DNS settings vary.

**Limits to tell users about:**

- [Android and iOS allow one VPN at a time](https://tailscale.com/kb/1105/other-vpns) [read]. A phone using another VPN can't use Tailscale.
- Tailscale lists mobile battery drain as a [known issue](https://tailscale.com/docs/reference/troubleshooting/mobile/battery-drains), and the [GitHub issue](https://github.com/tailscale/tailscale/issues/3363) is still open [read].
- A tailnet with custom access rules must allow our port.
- If a direct path fails, Tailscale [relays the traffic](https://tailscale.com/kb/1257/connection-types). That is slower, but still encrypted end to end [read].

**Free tiers of the alternatives:** ZeroTier's personal plan covers [10 devices on one network](https://www.zerotier.com/pricing/). NetBird's covers [5 users and 100 machines](https://netbird.io/pricing) [read].

### Operating system permissions

- **macOS** asks for [Local Network access](https://developer.apple.com/documentation/technotes/tn3179-understanding-local-network-privacy) the first time. VPN interfaces don't count as local, so Tailscale works even if the user says no. The first attempt may fail before the user answers, so retry. Builds need a stable signing identity or macOS may lose track of the choice [read].
- **Android 17** blocks local network access for apps targeting API 37 until the user grants [`ACCESS_LOCAL_NETWORK`](https://developer.android.com/privacy-and-security/local-network-permission) [read].
- **Android may treat Tailscale as local too.** [AOSP's list of local ranges](https://android.googlesource.com/platform/packages/modules/Connectivity/+/refs/heads/main/staticlibs/framework/com/android/net/module/util/NetworkStackConstants.java) includes `100.64.0.0/10`, which Tailscale uses. The [code that applies it](https://android.googlesource.com/platform/packages/modules/Connectivity/+/refs/heads/main/service/src/com/android/server/ConnectivityService.java) shows no VPN exception that I could find [read]. Test on a real phone. If confirmed, denying the permission breaks both paths.

### iroh in detail

[iroh](https://docs.iroh.computer) connects devices by public key, tries a direct path through home routers, and falls back to a relay. It is MIT or Apache-2.0. Version 1.7.0 came out on 10 December 2026.

**Terms and cost [read]:**

- n0's public relays are free and need no account, in the US, EU and Singapore.
- Their page says "[development and hobby use only](https://docs.iroh.computer/iroh-services/relays/public)", with no uptime promise. Only the latest stable iroh release is officially supported.
- The [rate limits are per connection and unpublished](https://docs.iroh.computer/relays/rate-limiting).
- n0 [can see IPs, device identities, timing and sizes](https://docs.iroh.computer/concepts/security-privacy), but not content. It also recommends "against using public relays for sensitive or confidential data". Clipboards often hold exactly that.
- n0's docs disagree with each other. The [DNS page](https://docs.iroh.computer/connecting/dns-address-lookup) still says you're "more than welcome to run production systems using the public relays". Trust the stricter page, and ask n0 before release.
- Paid shared relays [start at $19 a month](https://www.iroh.computer/pricing). Self-hosting is supported, and self-hosted relays have no rate limit by default.

**LAN-only use works.** I ran it with no relay, no DNS and no port mapping [verified]. There is a trap here. The preset named `N0DisableRelay` still publishes the device's IP addresses to n0's DNS service. Use `presets::Minimal` and turn off `portmapper_config` [read in the 1.7.0 source].

**Why it isn't the baseline:**

- **Battery.** iroh sends a heartbeat every 5 seconds on each path. Version 1.7.0 rejects longer intervals [read in source]. A developer [measured](https://github.com/n0-computer/iroh/issues/4651) about 5,200 packets sent per hour from an idle phone with two peers, roughly 1.4 GB a month on mobile data. My idle loopback connection sent 22 to 28 packets a minute [verified].
- **Poor path choice with VPNs.** It can [stay on a slow Tailscale path](https://github.com/n0-computer/iroh/issues/4678) while a faster one is available. That is our main setup [read, open].
- **Slow reconnect trap.** If a peer crashed and came back on a new port while we still held the old connection, reconnecting took 28 s twice and failed after 30 s once. Closing the old connection first cut it to about 1 ms [verified]. This matches an [open issue](https://github.com/n0-computer/iroh/issues/4600).
- **Upkeep.** Security fixes go [only to the newest minor version](https://docs.iroh.computer/about/release-policy), and minor versions can arrive every four weeks [read].

Look at iroh again as the single transport once the first two are fixed. It would then remove code from our side.

### The optional path

Offer a setting called "Connect over the internet without Tailscale (experimental)":

- Off by default, on desktops first.
- The screen states that n0 runs the relay, what n0 can see, and that it may be slow or unavailable.
- A field accepts the user's own relay address.
- Give all of a user's devices the same relay, and send iroh device IDs over the already trusted connection. That should avoid publishing anything to n0's DNS [assumed, needs a prototype].
- Use a separate iroh key, so our main device key never reaches n0.
- Build it as a compile-time feature, so the core app works without it.

If n0 closes the service, this setting stops working and nothing else changes.

## 2. Transport

### What I measured

I wrote a small Rust program that ran a client and a server as separate processes on loopback. All three transports used TLS 1.3 and mutual authentication. The Mac was busy at the time (load average about 16), so treat these as rough. Each cell shows both runs.

| Test | TLS over TCP | quinn 0.11.12 | iroh 1.7.0, no relay |
| - | - | - | - |
| Connect, authenticate, first clip confirmed (median) | 1.09 / 1.05 ms | 1.09 / 1.07 ms | 0.83 / 0.89 ms |
| 100-byte clip confirmed (median) | 0.10 / 0.08 ms | 0.15 / 0.09 ms | 0.16 / 0.10 ms |
| 100-byte clip confirmed (99th percentile) | 0.22 / 0.11 ms | 0.48 / 0.15 ms | 0.44 / 0.18 ms |
| 10 MB image confirmed (median) | 3.2 / 2.8 ms | 54 / 37 ms | 41 / 39 ms |
| 100-byte clip during a bulk transfer (99th percentile) | 0.5 / 0.2 ms | 15.9 / 10.9 ms | 17.8 / 11.6 ms |
| Write to a frozen peer reports success | Yes | Yes | Yes |
| Confirmation from the frozen peer within 2 s | No | No | No |

What this does and doesn't show:

- Loopback favours TCP, because the kernel does the work with large packets. Real Wi-Fi will narrow the image gap.
- The TCP bulk test used a second connection and had only 42 samples per run. The QUIC tests used a second stream on one connection.
- Nothing here ran between two machines.

This Mac's Wi-Fi round trip to its router was 3.1 ms at best, 7.0 ms on average and 65 ms at worst, over 60 pings [verified]. Even a good Wi-Fi hop costs far more than any difference between transports.

### Comparison

| Concern | TLS over TCP | QUIC | Noise over TCP |
| - | - | - | - |
| Small clips | Same | Same | Same [assumed] |
| Large images | Fastest here. Use a second connection so text never waits | Separate streams built in | Like TCP, with our own framing |
| Reconnect | Two round trips before data | One round trip | Two or more [assumed] |
| Changing network | Dial again | Can move a live connection | Dial again |
| Battery | We choose the heartbeat | quinn lets us choose, iroh doesn't | We choose |
| Firewalls | Widely allowed | Some networks block UDP | Like TCP |
| Tailscale's 1280-byte packets | The kernel handles it | Fits, since QUIC needs 1200 bytes | The kernel handles it |
| Debugging and other implementations | Every platform has it | Fewer choices | Few tools |

Tailscale [defaults to a 1280-byte packet limit](https://github.com/tailscale/tailscale/blob/main/net/tstun/mtu.go) [read].

**TLS over TCP wins.** It was fastest for images, equal for text, and leaves battery use in our hands. QUIC's real advantage is one fewer round trip when reconnecting, about 7 ms on this Wi-Fi. That isn't worth its costs today.

It also exposes less risky code to strangers on public Wi-Fi. The advisory database lists several 2026 crash and memory bugs in [quinn-proto](https://osv.dev/list?q=quinn-proto&ecosystem=crates.io), fixed by 0.11.19. A [high-severity bug in noq-proto](https://github.com/n0-computer/noq/security/advisories/GHSA-58v7-prvq-5462), which iroh uses, let any client crash a listener before 1.6.0 [read]. rustls has had advisories too, so all options need prompt updates.

**Noise** (`snow` 0.10.3) is a sound protocol, but we'd have to build versioning and framing that TLS already provides.

Hide the transport behind a small Rust trait: connect, accept, send frame, receive frame, peer key. That lets iroh plug in, and lets tests use an in-memory version.

### Crates

Versions and licences come from crates.io, checked today [verified].

| Job | Crate | Version | Licence |
| - | - | - | - |
| Async runtime | `tokio` | 1.x | MIT |
| TLS | `rustls` | 0.23.49 | Apache-2.0, ISC or MIT |
| TLS on tokio | `tokio-rustls` | 0.26.6 | MIT or Apache-2.0 |
| Device certificate | `rcgen` | 0.14.12 | MIT or Apache-2.0 |
| LAN discovery | `simple-dns`, instead of `mdns-sd`. See docs/DESIGN.md | 0.13.1 | MIT |
| Interface changes | `if-watch` | 3.2.2 | MIT or Apache-2.0 |
| Pairing code | `spake2` | 0.4.0 | MIT or Apache-2.0 |
| Content hash | `blake3` | 1.8.9 | CC0-1.0 or Apache-2.0 |
| Messages | `prost` | 0.14.6 | Apache-2.0 |
| Key storage | `keyring-core` plus one store crate per OS | 1.1.0 | MIT or Apache-2.0 |
| Kotlin bindings | `uniffi` | 0.33.0 | MPL-2.0 |
| Optional path | `iroh` | 1.7.0 | MIT or Apache-2.0 |

`rustls` 0.24 is in development, so expect an API change. On Android, prefer the system's `NsdManager` for discovery, since it avoids managing multicast locks ourselves [assumed].

## 3. Speed budgets

These are targets. "Copy to paste" means from the copy until the other device's clipboard holds the clip.

| What the user does | Typical | 95% of the time |
| - | - | - |
| Copy text, same LAN | 80 ms | 180 ms |
| Copy text, Tailscale direct, different networks | 150 ms | 350 ms |
| Copy text, Tailscale relayed | 250 ms | 600 ms |
| Copy a 2 MB screenshot, same LAN | 350 ms | 800 ms |
| Copy a 2 MB screenshot, different networks | 1.2 s | 3 s |
| Desktop reconnects after wake, once the network is up | 300 ms | 1 s |
| Desktop reconnects after opening the lid, including Wi-Fi | 2 s | 4 s |
| Phone has the latest text after unlock | 400 ms | 1.2 s |
| Dead peer noticed while sending a clip | 300 ms | 1.5 s |
| Dead peer noticed while idle, desktop | 5 s | 7 s |
| Dead peer noticed while idle, phone with screen on | 8 s | 12 s |

**Where the text budget goes.** macOS has no clipboard change event, so the app must poll [assumed]. Polling every 100 ms costs 50 ms on average and 100 ms at worst. Hashing, encrypting and writing should take under 10 ms. Wi-Fi takes the rest. The polling interval is therefore the biggest thing we control. Try 50 ms while the user is active and measure the energy cost.

**Where the screenshot budget goes.** At 200 Mbit/s of real Wi-Fi throughput, 2 MB takes 80 ms. On a 20 Mbit/s home upload it takes 800 ms. Allow up to 150 ms to produce the PNG, and use the PNG already on the clipboard if there is one. These are arithmetic and assumptions, not measurements.

## 4. Moving between LAN and Tailscale automatically

The user never picks a network. There is one entry per device.

1. **Share addresses.** On every connection, each device sends its current LAN and VPN addresses and port. Peers remember them.
2. **Try everything at once.** When a connection is needed, dial the last good address, any mDNS results and the Tailscale address in parallel. The first one that proves the right device key is used immediately. [RFC 8305](https://www.rfc-editor.org/rfc/rfc8305) suggests 250 ms gaps between attempts to spare servers, but a few dials to our own devices don't need that.
3. **Prefer the faster path.** Compare measured round-trip times. Prefer the LAN when they're close, but never by type alone. That rule causes iroh's slow-VPN bug.
4. **Keep a spare on desktops.** Hold one LAN and one Tailscale connection to each online computer. Phones keep one, to save battery.
5. **Hedge.** If a small clip isn't confirmed within 300 ms, send it again on the spare path and start redialling. The clip ID makes duplicates harmless.
6. **Switch before closing.** Open and check the new path before dropping the old one.

Start this on any of these events: launch, wake, network change, screen on, a peer appearing on mDNS, a missed heartbeat or a late confirmation.

When someone leaves home, the phone sees Wi-Fi drop, dials all known addresses, and Tailscale answers. When they return, mDNS or the saved LAN address wins and traffic moves back.

We can't switch Tailscale on for the user. If it's off, say so plainly: "Pixel isn't on this network. Turn on Tailscale on both devices to sync from anywhere."

Dialling a saved home address on café Wi-Fi may reach a stranger's machine. That is safe, because the client checks the pinned key before sending its own certificate or any clip.

## 5. Pairing

### What the user does

**Phone: one step.** The computer shows a QR code on first launch. The user scans it. Both screens say "Paired", and the computer offers Undo.

**Another computer: two steps.** Nearby computers appear in a list. The user clicks one, which shows a six-digit code, and types that code on the first computer.

**Every later device: pair it once, with any existing device.** The existing device introduces it to the rest. Every device shows a notice such as "Pixel was added by MacBook". Syncthing's [introducer feature](https://docs.syncthing.net/users/introducer.html) sets the precedent, along with a warning. Removed devices there can be re-added by accident, so ours needs permanent removal records.

For computers without a screen, `clipsync pair` prints the same link the QR holds. Paste it on the other machine.

### Device identity

Each device creates an Ed25519 key pair on first launch and wraps it in a self-signed certificate. The public key is the device's identity. Both sides must present the exact key saved at pairing. No certificate authority is involved.

The rustls verifier must check the TLS signature as well as the key. Accepting a matching certificate without checking the signature would let anyone who has seen the public certificate impersonate the device.

### QR pairing

The code holds a link with the protocol version, the computer's public key, a random 128-bit one-time secret, its addresses and an expiry time.

1. The phone connects and checks the computer's key against the QR. An attacker in the middle fails here.
2. The phone sends an HMAC made with the secret. It covers both public keys and a value unique to this TLS session ([RFC 9266](https://www.rfc-editor.org/rfc/rfc9266)). The computer now knows this phone saw the screen.
3. Both save each other's key. The secret is destroyed.

The code works once and expires after two minutes. The remaining risk is someone photographing the screen and connecting first. The "Paired with..." notice and Undo cover that, so an extra confirmation isn't needed.

### Six-digit code

Six digits are easy to guess offline, so never hash them and compare. Use SPAKE2, which gives an attacker one guess per attempt. Combine it with the TLS session's unique value.

This is how Android's wireless debugging pairs. Its [source](https://android.googlesource.com/platform/packages/modules/adb/+/refs/heads/main/pairing_connection/pairing_connection.cpp) adds exported TLS key material to the code, then runs SPAKE2 [read]. Copy that design:

- Mix in both public keys and the session value, and have both sides confirm the result before saving anything.
- Allow three wrong attempts per code, and expire it after two minutes.
- Accept pairing connections only while the pairing window is open.

The `spake2` crate [has never been independently audited](https://github.com/RustCrypto/PAKEs/tree/master/spake2) [read]. It runs inside TLS during a two-minute window, which limits the exposure. Get this module reviewed first.

I rejected "do these numbers match?" prompts. They take fewer keystrokes, but people click yes without looking.

**Possible shortcut for later.** If Tailscale reports that both computers belong to the same user, offer one-click pairing with an Accept on the other side. That trusts Tailscale's account system, so keep it optional.

### Removing a device

- Close its connections at once and delete its key.
- Save a permanent removal record and send it to the other devices. A removed key can't be introduced again.
- Turn off TLS session resumption, so a removed device can't reconnect with an old session.
- Tell the user that removal doesn't erase clips the device already received, and that offline devices learn of it when they reconnect.

Any paired device can remove others, so a stolen, unlocked phone could too. Show a notice on every device for each change.

### Key storage

| OS | Store | Notes |
| - | - | - |
| macOS | Keychain, `apple-native-keyring-store` 1.0.3 | Unsigned builds may prompt after each update [assumed] |
| Linux | Secret Service, `zbus-secret-service-keyring-store` 2.0.0 | May be missing on minimal desktops. Fall back to a file only the user can read, and say so in settings |
| Android | Encrypt the key file with an Android Keystore key | Exclude it from backups, or two phones could share an identity |
| Windows, later | `windows-native-keyring-store` 1.1.0 | Not tested |

## 6. Sync protocol

### Messages

Each frame is a 4-byte length followed by a Protocol Buffers message. Protobuf ignores fields it doesn't know, so older apps survive small additions.

The TLS handshake carries the major version as `clipsync/1`. Pairing uses `clipsync-pair/1`, which keeps strangers away from the normal protocol. `Hello` carries the minor version and a feature list. If major versions differ, the UI says "Update Clip Sync on MacBook" instead of failing silently.

| Message | Purpose |
| - | - |
| `Hello` | Device name, versions, addresses, features, current clip's ID and age |
| `Clip` | ID, origin, order stamp, hash, types, size, and the text itself if small |
| `Want`, `Chunk` | Request and send large content |
| `Ack` | `received`, `applied` or `refused` with a reason |
| `Ping`, `Pong` | Proof of life and round-trip time |
| `Members` | Added and removed devices |
| `Goodbye` | Sleeping, quitting or paused, so peers update at once |

A clip has a random 128-bit ID, the device where the user copied it, and a BLAKE3 hash of its content. A clip may hold several formats, such as plain text and HTML.

Devices send clips only to their direct peers and never forward them. Since every device knows every other, that is enough, and it removes one source of loops. The cost is that A can't reach C through B.

### Preventing loops

1. **Mark our own writes.** Remember the clipboard change number after writing, and add a private marker with the clip ID. Ignore changes that carry it.
2. **Compare with the current clip only.** If a new change has the same hash as the current clip, do nothing. Don't compare against older clips, or copying A, then B, then A again would fail.
3. **Ignore repeated clip IDs.**

**Apple's Universal Clipboard** needs its own handling, because two Macs can receive the same clip from Apple and from us. macOS marks clips from another Apple device with [`com.apple.is-remote-clipboard`](http://nspasteboard.org) [read].

- Default: never send a marked clip onwards. This stops the echo.
- Option: "Share iPhone copies with my other devices". Wait 500 ms, then send only if no peer has offered the same hash. If two Macs send it anyway, matching hashes merge them.
- Clips we write on a Mac will normally spread to the user's iPhone, which is useful. Apple's [`currentHostOnly`](https://developer.apple.com/documentation/appkit/nspasteboard/contentsoptions/currenthostonly) option prevents that if it causes trouble [read].
- Test whether reading a marked clip blocks while the iPhone sends it, and whether Apple alters image bytes. If it does, hash the decoded pixels [assumed].

### Which clip wins

The newest copy should win, even when clocks disagree.

**While connected,** use a hybrid logical clock. Each stamp holds the time, a counter and the device ID. A device always stamps its next copy later than anything it has seen. If you see a clip and then copy something, yours wins, whatever the clocks say. Two copies made at the same instant are settled by device ID, so every device picks the same winner.

**After being offline,** don't trust stamps. Each device says how many seconds ago its clip was copied, measured with a timer that keeps running during sleep. The more recent one wins.

### Confirmations

| UI text | Allowed when |
| - | - |
| Sending | The clip has been written to the connection |
| Received by MacBook | MacBook has all the content and the hash matches |
| On MacBook's clipboard | MacBook's system clipboard accepted it |
| Not delivered to MacBook, retrying | No confirmation after 1.5 s for text |

Images get a progress bar and a stall timeout instead of a fixed limit.

### Offline devices

Apple's version keeps a clip available only ["briefly"](https://support.apple.com/en-us/102430) [read]. Pasting an hour-old clip by surprise is worse than pasting nothing new. So:

- Keep only the latest clip for each offline device, in memory. Never queue a history.
- On reconnect, apply it if it's under 5 minutes old and newer than the receiver's own clip.
- If it's older, don't touch the clipboard. A "Get last clip" button can fetch it.

### Sizes and images

| Content | Behaviour |
| - | - |
| Text up to 256 KB | Sent inside the `Clip` message |
| Images up to 10 MB on a fast path | Pushed straight away, so paste is instant |
| Images over 2 MB on mobile data | Announced, fetched when the user asks |
| 10 to 50 MB | Announced, then fetched with progress |
| Over 50 MB | Refused with a visible reason. Adjustable |

Pushing uses more data than fetching at paste time, but fetching would freeze the app the user is pasting into. Speed wins on a LAN.

Send large content over the second connection in chunks of up to 256 KB. Cancel the transfer if a newer clip arrives. Write to the clipboard only once the hash matches.

## 7. Staying connected

"Connected" must mean "this device answered us recently". It must never mean "the socket is still open".

**States shown to the user:** Connected, Checking, Reconnecting, Asleep, Not reachable. Each links to a plain reason and the time of last contact.

**Heartbeats:**

| Situation | Ping every | Give up after |
| - | - | - |
| Desktop | 5 s | 2 s without a reply |
| Laptop on battery | 15 s | 2 s |
| Phone, screen on | 10 s | 2 s |
| Phone, screen off | Disconnect after 60 s | Shown as Asleep |

Any received message counts as a reply. On battery, laptops miss the 7 s idle target, but a send still exposes a dead peer within 1.5 s.

**Sleep and wake:**

- Before sleep, send `Goodbye` so peers show Asleep at once.
- After wake, treat every connection as suspect. Test it for 500 ms while dialling fresh ones.
- Also detect sleep by comparing a clock that stops during sleep with one that doesn't, in case the system event is missed.

**Reconnecting:**

- Retry immediately, then after 0.25, 0.5, 1, 2 and 5 s, then every 10 s. Add small random variation. Phones stop retrying with the screen off.
- Never stop for good on a desktop. A failed attempt must always schedule the next one.
- Any network, wake or discovery event resets the delay and retries at once.
- One supervisor task per device owns this logic. If a connection task crashes, the supervisor starts another.
- Close the old connection before relying on a new one. My iroh test shows why.

**Android.** Doze [suspends network access](https://developer.android.com/training/monitoring-device-state/doze-standby) on an idle phone [read]. Rather than fight that, reconnect when the screen turns on and fetch the latest clip. The user needs a moment to open an app and paste, which hides the reconnect. The cost is that a sleeping phone doesn't receive clips until it wakes. Test this early on a real phone, since it's the riskiest part of the "instant" promise.

## 8. Security checklist

**Connections**

- [ ] TLS 1.3 only, with both sides authenticated. No TLS early data or session resumption.
- [ ] Signature check in the custom verifier. Test it with the right certificate and the wrong private key.
- [ ] Unknown keys are dropped before any message is parsed.
- [ ] 5 s handshake limit, 16 pending handshakes at most, and a rate limit per address.

**Input from peers**

- [ ] Reject oversized frames before allocating memory. Allow 4 KB during pairing and 1 MB per frame afterwards.
- [ ] Limit image dimensions as well as bytes, to stop decompression bombs.
- [ ] Never open links, run content or use a filename from a peer as a path.
- [ ] Fuzz the frame decoder and the pairing messages.

**Clipboard privacy**

- [ ] Skip clips marked [concealed or transient](http://nspasteboard.org) by password managers. Respect Android's sensitive flag.
- [ ] No clip content, hashes, codes or keys in logs or crash reports.
- [ ] No history on disk by default. Provide a pause switch.

**Discovery**

- [ ] mDNS adverts contain a random ID and version, not the user's or device's name. Show the name only while pairing.
- [ ] Accept that someone on the same network can detect that Clip Sync is running, and can read the device's public key by connecting.

**Keys and releases**

- [ ] Keys in the OS store, with a visible warning for the Linux file fallback.
- [ ] `cargo audit` and `cargo deny` on every build.
- [ ] Signed releases and a published contact for security reports.

**Not covered:** malware on a paired device, or another local app reading the clipboard.

## 9. Test plan on one Mac

### Setup

Give the app these developer options:

- `--profile <folder>` for a separate identity, settings and key file
- `--port <n>` for a separate listener
- `--fake-clipboard` for a clipboard controlled through a local test socket, so tests never touch the real one
- `--peer <address>` to skip mDNS

Run three instances, A, B and C. Put a small proxy between them that can add delay, limit speed, drop, freeze or cut traffic. Write it as a normal user program, so no admin rights are needed.

For timing logic, use [`turmoil`](https://crates.io/crates/turmoil) 0.7.2 or tokio's paused clock. Hours of retries then run in seconds, and the same seed repeats a failure.

### Tests and targets

| Test | How | Pass |
| - | - | - |
| Text speed, app overhead only | 1,000 clips between fake clipboards | 99% under 5 ms |
| Text speed, real clipboard | One instance on the real clipboard | 95% under 120 ms |
| Image speed | 2 MB and 10 MB on loopback | 95% under 50 and 150 ms |
| Text during an image | 10 MB at 50 Mbit/s with text alongside | 95% under 100 ms |
| Frozen peer | `kill -STOP` on B | "Connected" gone within 7 s idle, 1.5 s when sending |
| Crash and return | `kill -9` B, restart on a new port | Reconnected within 1 s |
| Silent cut | Proxy drops everything without closing | Same as frozen peer |
| Long outage | B away for 8 simulated hours | Reconnects within 10 s of return |
| Repeated failure | 1,000 failed dials, then success | Still connects |
| LAN to VPN | Two proxies, then cut the fast one mid-clip | Clip arrives once, within 500 ms |
| Loops | Three devices, random copies for 10 minutes | One delivery per clip per device, then silence |
| Apple echo | Fake clipboard adds Apple's marker | Nothing sent back |
| Clock skew | Clocks one hour apart, random copies | All devices agree |
| Stale clip | Reconnect after 4 and 6 minutes | First applied, second not |
| Wrong key | Valid certificate, wrong private key | Refused |
| Man in the middle | Proxy ends TLS during QR and code pairing | Pairing fails both ways |
| Code guessing | Four wrong codes | Code cancelled after the third |
| Removal | Remove C while B is offline | B refuses C after syncing |
| Bad input | Fuzz for at least an hour | No crash, memory stays limited |

**Measuring speed.** Instances on one Mac share a clock, so record a time at each stage: copy noticed, sent, received, written, confirmed. Report the median, 95th and 99th percentiles, and fail the build if a target regresses by 20%. Between real devices, measure the round trip instead.

### What one Mac can't prove

These need a second machine or a phone: real Wi-Fi speed, mDNS between devices, true sleep and wake, Android Doze and battery, Tailscale moving between networks, Android 17's permission rules and Universal Clipboard. One Android phone and one Linux machine cover most of the list.

## 10. Top risks

1. **Android in the background.** Doze and the clipboard rules limit what's possible. Prototype this first.
2. **Local network permission.** Saying no may block both LAN and Tailscale on Android 17. Ask at the moment of pairing, with a clear reason.
3. **Tailscale is a separate product.** Users must install it, sign in and keep it running, and phones allow one VPN. Without it, sync works only on the same network.
4. **The optional iroh path depends on n0.** The service is free, limited and not promised. Never make it a requirement.
5. **Pairing is security code we write ourselves.** The parts are proven, but `spake2` is unaudited. Keep this module small and get it reviewed.
6. **The budgets are untested on real networks.** Measure between two machines before promising any number publicly.

## 11. Build order

1. The TLS transport, supervisor, heartbeats and fake clipboard, passing the fault tests.
2. QR pairing, then the six-digit code.
3. mDNS, address sharing and automatic path switching.
4. An Android prototype that measures unlock-to-ready time and battery use.
5. Images on the second connection.
6. The iroh option, only if users ask for sync without Tailscale.
