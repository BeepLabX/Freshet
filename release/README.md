# Releases

`update-key.pub` is the public half of Freshet's update signing key (ed25519, hex).
Release builds carry it, and an installed Freshet only accepts an update list
signed with the matching private key, kept as the `FRESHET_FEED_KEY` repository
secret. Never commit the private key.

Run the **release** workflow from the Actions tab. It first runs the self-update
end-to-end check and the measurements, then builds, packs the installer with
Velopack, signs `releases.win.json`, and publishes a GitHub release (a pre-release
unless unticked). Pre-releases are not offered as in-app updates.
