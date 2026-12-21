# Alpha branding approval

The project owner authorized distribution of the existing owner-supplied
Automexia artwork for `0.0.1-alpha` on 2026-10-12. On the same date, the owner
authorized `0.0.2-alpha` through the same unsigned Windows and ad-hoc-signed
macOS alpha channel, retaining the existing artwork.
On 2026-10-13, the owner requested updated release files with the DLL fixes and
branded installer. `0.0.3-alpha` carries those changes through the same channel
and retains the approved artwork; earlier releases remain immutable.
On 2026-12-20, the owner requested the next alpha release. `0.0.6-alpha` retains
this artwork and the same unsigned/ad-hoc channel; earlier releases remain immutable.
On 2026-10-15, the owner requested the next alpha after verifying the WSL fixes.
`0.0.4-alpha` retains this artwork and the same unsigned/ad-hoc channel.
On 2026-12-13, the owner requested the next alpha release. `0.0.5-alpha` retains
this artwork and the same unsigned/ad-hoc channel; earlier releases remain immutable.
On 2026-12-21, the owner approved the same artwork for the whole alpha channel.
Every `X.Y.Z-alpha` release that ships the artwork with the source digest recorded
in `ASSET-MANIFEST.toml`, through the same unsigned/ad-hoc channel, is covered, so
a weekly alpha needs no change to this approval. It binds the exact source image:
a different image changes the digest and ends the approval until the owner approves
it. The owner can revoke it at any time by setting `owner_authorized = false` or
removing `channel` in the `[first_alpha]` table of `ASSET-MANIFEST.toml`; the
release then refuses to build until the owner approves again. Earlier releases
remain immutable.
The source image and its SHA-256 remain recorded in `ASSET-MANIFEST.toml`.

The release verifies that source digest, all eight PNG dimensions, and the
Windows ICO and macOS ICNS container bounds. Native package tests verify the
shipped platform metadata and icons. The release manifest records asset hashes.

This approval covers the alpha releases named above and the alpha channel as
recorded on 2026-12-21. It is not an independent rights opinion
or a claim that editable vector sources and all stable-release variants exist.
The stable `[release]` approval and rights-review fields remain unchanged.
