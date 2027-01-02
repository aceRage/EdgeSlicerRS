# The Mobile Hub

The EdgeSlicer phone apps connect to a *hub*: a small web server on your network that shows them the printers, plays their cameras, keeps what happened and passes on pause, resume and stop. There are two ways to have one, and both are the same code (`crates/edge-hub`):

- **In the desktop app**: *View > Mobile Hub...*, "Let phones connect". It runs while the app does.
- **On its own**: `edge-hub` (`apps/hub`), a program without a window or the slicing engine, for a computer that is always on.

It is off until you turn it on, and nothing listens before. Then every device on your network can reach its port (13640, or the next free one up to 13659), but only a phone with the link gets an answer. The link opens everything: treat it as a key. All phones have the same link, so forgetting a phone does not shut it out. For a phone that was lost or given away, make a new link and forget the paired phones with it (`edge-hub new-link --forget`); without that, a paired phone may fetch the new link by itself.

```sh
cargo build --profile hub -p edge-hub-program     # target/hub/edge-hub
edge-hub add --name Shed --address 192.0.2.7 --key
edge-hub add --name Studio --address 192.0.2.8 --type flashforge --serial NUMBER --key   # its check code
edge-hub add --name Loft --address 192.0.2.9 --type crealityprint                         # a K3, K2 or K1
edge-hub run
edge-hub link                                     # in another terminal: the code to scan
```

`edge-hub help` lists the other commands. Its files are in `~/.local/share/edge-hub` (macOS: `~/Library/Application Support/edge-hub`), readable by you alone; the printers' keys are in one of them, as such a computer has no keychain. Service files for systemd and launchd are in `apps/hub/service`.

The H.264 of a camera (Bambu Lab X1, H2, P2, X2D) goes to the phones as the printer coded it, only packed anew, so it needs no `ffmpeg` and little of the computer. The bridge plays one Bambu Lab camera at a time: a second one is refused, in plain words, until the first is left.

The link opened in a browser, and the Stream tab of the phone apps, show all cameras on one page.

The phones are notified when a print starts, pauses, runs out of filament, fails or ends, also when they are away from home. A phone registers for it by itself once its app may show notifications. Each notification is encrypted on this computer for the one phone it is for (RFC 8291), signed with the hub's own key and handed to EdgeSlicer's push service, which passes it on to Apple or Google; none of them can read it. They see the phone's push token, the size, when it was sent, how urgent it is and an id that does not tell the printer. Nothing is sent before a phone has registered; "Notify the phones of what happens on the printers" in the dialog, or `edge-hub notify off`, turns it off. A new link ends the notifications of every phone until it is paired again. If two hubs on one computer watch the same printer, the first that has something to tell does so. With the C++ application that holds for Bambu Lab printers alone: it knows a Snapmaker by its serial number, which this hub does not, so both would tell of the same U1. While the push service does not answer, up to 32 notifications wait in memory, each for half an hour at most.

Who turns it on in the app also has the progress of a print kept up to date while the app is closed: the Live Activity on an iPhone's lock screen, or the ongoing notification on Android. An iPhone's Live Activity cannot be encrypted, because the system reads it itself. So Apple and the push service see a state, how far the print is, the layer and when it will be done, with an id for the printer that tells nothing. They do not see the names of the printer and the file. Android's is encrypted like a notification. Progress goes out about once for each percent, and at least every three minutes.

*Skip objects* on the phone leaves out objects of the print that runs, on a Snapmaker U1 and any other Klipper printer with `[exclude_object]`, when the file was sliced with object labels. It cannot be undone, so the hub reads the printer again before each one and refuses an object that is not in this print, the last one left, and a choice made while another print was running; afterwards it asks the printer whether it did it. What a printer was told and does not show yet counts as gone from then on. On a Bambu Lab printer it works for plates this app sent there in the last week: such a printer knows its objects by numbers alone, so the app keeps their names and outlines from the file it sent. It takes a print for the file it sent only while it is the first one of that name since, with as many layers as the file has; for any other, and after the app was closed or away from the printer where the printer gives its prints no number, it says why nothing can be skipped.

*Remote access* lets your phone reach the hub from anywhere, through your own [Tailscale](https://tailscale.com) on this computer and on the phone, signed in to the same account. It is off until you turn it on, in the Mobile Hub window or with `edge-hub remote on`, and until then Tailscale is not even asked. The hub is published with `tailscale serve`, which only the devices in your own network there can reach; Tailscale Funnel, which opens an address to the internet, is never used, and where it is on for this computer the hub is not published. Such a phone needs the link like any other, and only devices of the account this computer is signed in with are let in. If you turn Funnel on for this computer's address later, what comes from the internet is still turned away, and the hub takes its address away the next time it looks: when it is opened, or when you open the Mobile Hub window or turn remote access on again. Remote access ends when the hub closes, with the app or with `edge-hub run`, and comes back when it is opened again; if Tailscale did not take the address away then, the window and `edge-hub status` say so, and the hub tries again. On Linux your user needs to be allowed to do this once: `sudo tailscale set --operator=$USER` (for the service, `--operator=edge-hub`).

Not there yet: slicing and reprinting from the phone. Bambu Lab printers need the separate UltraNet bridge and are shown by the desktop app's hub alone.
