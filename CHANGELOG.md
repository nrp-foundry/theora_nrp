# Changelog

## 0.1.0

- First release: a native port of the decoder of [libtheora](https://github.com/xiph/theora)
  1.1.1 by the Xiph.Org Foundation, `libtheoradec`, moved out of Noolith (a game of the
  author's), where it was `theora-rs`: `decode_headerin` with `Info`, `Comment` and
  `SetupInfo` for the headers, `DecCtx` for the frames, post-processing at levels 0 to 7, and
  `th_decode_ctl`'s other requests as methods. Its packets come from
  [ogg_nrp](https://github.com/OctoKeights/ogg_nrp), the port of libogg.

- **Checked against libtheora.** Every plane of every frame matches libtheora's, at every
  post-processing level, on twenty-six videos whole and damaged (see
  [Verification](docs/verification.md)).

- **Faster than libtheora's plain C.** About 30% less time on a game's video (see
  [Performance](docs/performance.md)).
