# theora_nrp

**A Theora video decoder in pure, safe Rust, picture for picture as libtheora.**

**Overview** · [Guide](docs/guide.md) · [Verification](docs/verification.md) · [Performance](docs/performance.md)

---

theora_nrp is a native Rust port of the decoder of [libtheora](https://github.com/xiph/theora)
1.1.1 by the Xiph.Org Foundation, `libtheoradec`: the video codec of Ogg files (`.ogv`),
which many games of the 2000s played their films in. It reads a stream's headers, decodes
its frames into Y'CbCr pictures, and filters them as libtheora's post-processing does.

## Highlights

- **Byte-for-byte pictures.** Every plane of every frame matches libtheora's, at all eight
  post-processing levels, damaged streams included.

- **Every pixel format.** 4:2:0, 4:2:2 and 4:4:4, frames of any size the format allows, and
  streams of the format's first version.

- **Faster than libtheora's plain C.** About 30% less time on a game's video (see
  [Performance](docs/performance.md)).

- **Only Ogg under it.** Its packets come from [ogg_nrp](https://github.com/OctoKeights/ogg_nrp),
  the port of libogg; nothing else, no C compiler, no build script.

- **No `unsafe` code.** Enforced by `#![forbid(unsafe_code)]`.

## Installation

```toml
[dependencies]
theora_nrp = "0.2"
```

## Quick start

```rust,no_run
use theora_nrp::{decode_headerin, Comment, DecCtx, Info, Packet};

fn frames(packets: &[Vec<u8>]) -> Option<usize> {
    let mut info = Info::new();
    let mut comment = Comment::new();
    let mut setup = None;
    let mut decoder: Option<DecCtx> = None;
    let mut frames = 0;
    for (number, bytes) in packets.iter().enumerate() {
        let packet = Packet {
            packet: bytes,
            b_o_s: i64::from(number == 0),
            packetno: number as i64,
            ..Packet::default()
        };
        if decoder.is_none() {
            let read = decode_headerin(&mut info, &mut comment, &mut setup, &packet);
            if read < 0 {
                return None; // not a Theora stream
            }
            if read > 0 {
                continue; // a header
            }
            // The first video packet: the headers are complete.
            decoder = Some(DecCtx::alloc(&info, setup.as_ref()?)?);
        }
        let decoder = decoder.as_mut()?;
        if decoder.packetin(&packet, None) >= 0 {
            let [y, cb, cr] = decoder.ycbcr_out();
            // y.data[row * y.stride + column], and so on.
            frames += 1;
        }
    }
    Some(frames)
}
```

The packets come out of an Ogg file with ogg_nrp: `examples/dump.rs` has the whole way from
a file's bytes to pictures. The [Guide](docs/guide.md) has the headers, post-processing,
seeking, and where the crate differs from libtheora.

## Licence

BSD 3-clause, as libtheora is; see [`LICENSE`](LICENSE), which keeps libtheora's copyright
notice.

Bug reports and contributions are welcome, above all any stream that theora_nrp decodes
differently from libtheora.
