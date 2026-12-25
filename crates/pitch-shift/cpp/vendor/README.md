# Vendored sources

Unmodified copies, both MIT licensed (see `LICENSE.txt` next to each).

| Folder | Upstream | Version |
|---|---|---|
| `signalsmith-stretch` | https://github.com/Signalsmith-Audio/signalsmith-stretch | commit `c5987267e6ad42ff9b620b2802c4600472e85818` (2025-06-14, 8 commits after 1.3.0; the header calls itself 1.3.1) |
| `signalsmith-linear` | https://github.com/Signalsmith-Audio/linear | commit `157b448e390663e78d845ca9f8dad65140f686ad` (2025-06-12, 4 commits after 0.1.2) |

They were taken from the published crate `signalsmith-stretch` 0.1.3
(SHA-256 of the `.crate` file:
`51dae6f10b5532510f65c309c4d868babe3aecf6ce0782678081338311f176fd`), and the
commits above were found by matching the file contents against the upstream history.

Only the headers that are compiled are here. `linear.h` and `platform/` of Signalsmith
Linear are left out: `stft.h` needs only `fft.h`, and the platform files are for
Accelerate and IPP.
