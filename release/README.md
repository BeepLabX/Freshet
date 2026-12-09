# Releases

`update-key.pub` is the public half of Freshet's update signing key (ed25519, hex).
Release builds carry it, and an installed Freshet only accepts an update list
signed with the matching private key, kept as the `FRESHET_FEED_KEY` repository
secret. Never commit the private key.

Run the **release** workflow from the Actions tab. It first runs the self-update
end-to-end check and the measurements, then builds, packs the per-machine MSI with
WiX 5.0.2 (`Freshet.wxs`; build tool only, never shipped, do not move to 6.x), signs
`releases.win.json`, and publishes a GitHub release (a pre-release unless unticked).
Pre-releases are not offered as in-app updates.

A release carries four files: `Freshet-<version>-win-x64.msi` (first install and
what an installed copy downloads to update), `BeepLabX.Freshet-2.2.2-full.nupkg` (the
per-user notice build, kept in every release so 2.0-2.2 installs update to it and are
pointed to the MSI download; nothing moves them automatically), `releases.win.json`
(the update list: the MSI entry, plus the 2.2.2 package for 2.0-2.2)
and `releases.win.json.sig` (its signature). SHA-256 hashes are in the release text. GitHub adds its own source code
archives to every release; those cannot be removed.
