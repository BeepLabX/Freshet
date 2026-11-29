# Releases

`update-key.pub` is the public half of Freshet's update signing key (ed25519, hex).
Release builds carry it, and an installed Freshet only accepts an update list
signed with the matching private key, kept as the `FRESHET_FEED_KEY` repository
secret. Never commit the private key.

Run the **release** workflow from the Actions tab. It first runs the self-update
end-to-end check and the measurements, then builds, packs the installer with
Velopack, signs `releases.win.json`, and publishes a GitHub release (a pre-release
unless unticked). Pre-releases are not offered as in-app updates.

A release carries four files: `BeepLabX.Freshet-win-Setup.exe` (first install),
`BeepLabX.Freshet-<version>-full.nupkg` (what an installed copy downloads to update),
`releases.win.json` (the update list the app reads) and `releases.win.json.sig` (its
signature). SHA-256 hashes are in the release text. GitHub adds its own source code
archives to every release; those cannot be removed.
