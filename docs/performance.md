# Performance

[Overview](../README.md) · [Guide](guide.md) · [Verification](verification.md) · **Performance**

---

`examples/dump.rs` decodes a video and hashes every picture; `compare/dump.c` does the same
with libtheora. Timed on one of the games' videos of [Verification](verification.md) (640 by
368, 235 frames), on one core:

| Decoder | Time, every picture hashed |
|---|---|
| libtheora, its plain C built with `-O2` | 0.52 s |
| theora_nrp | 0.37 s |

That is about 30% less time than libtheora's plain C, and some 635 frames a second at that
size.

libtheora's builds for x86 have assembly for the inner loops (the inverse DCT, the loop
filter, the copies of blocks), which this comparison leaves out, and which theora_nrp has no
counterpart of: against such a build it may be slower.
