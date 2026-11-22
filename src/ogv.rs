//! High-level `.ogv` demultiplexing Theora video decoder built on
//! [`ogg_nrp::OggDemuxer`].

use crate::decode::DecCtx;
use crate::info::{Comment, Info, SetupInfo, decode_headerin};
use crate::{TH_DUPFRAME, TheoraError, YCbCrBuffer};
use alloc::vec::Vec;
use ogg_nrp::{OggDemuxer, Packet, PacketOut};

/// An event produced by [`OgvDecoder::next_event`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum OgvEvent<'a> {
    /// All three Theora headers (`0x80` identification, `0x81` comment, and
    /// `0x82` setup) have been parsed and the [`DecCtx`] video decoder is now
    /// initialized.
    Headers {
        /// The stream's video parameters.
        info: &'a Info,
        /// The stream's vendor string and user comments.
        comment: &'a Comment,
    },
    /// A Theora video data packet was decoded into a frame.
    VideoFrame {
        /// The full encoded Y'CbCr frame planes (as from [`DecCtx::ycbcr_out`]).
        ycbcr: YCbCrBuffer<'a>,
        /// The decoded frame's granule position.
        granulepos: i64,
        /// The 0-based frame index (`Info::granule_frame(granulepos)`).
        frame: i64,
        /// The end time of the frame in seconds (`Info::granule_time(granulepos)`).
        time: f64,
        /// `true` when the packet was a 0-byte dropped frame ([`TH_DUPFRAME`]),
        /// leaving the picture unchanged from the previous frame.
        duplicate: bool,
    },
    /// A packet from a non-Theora, non-Skeleton sibling logical stream (such as
    /// a Vorbis audio stream), yielded in container order so callers can pass it
    /// directly to an audio or subtitle decoder.
    Packet {
        /// Logical stream serial number (`ogg_nrp::Page::serialno`).
        serialno: i32,
        /// The demuxed Ogg packet.
        packet: Packet<'a>,
    },
}

/// A high-level `.ogv` container demuxer and Theora video decoder.
///
/// `OgvDecoder` wraps [`ogg_nrp::OggDemuxer`] and [`DecCtx`] to:
/// - discover the primary Theora stream and unpack its three headers,
/// - silently skip Ogg Skeleton (`fishead\0` / `fisbone\0`) metadata streams,
/// - synchronize the decoder's granule position whenever a video packet carries
///   `granulepos >= 0` and decode video frames, and
/// - yield packets belonging to sibling elementary streams (such as Vorbis audio)
///   as [`OgvEvent::Packet`].
#[derive(Debug)]
pub struct OgvDecoder {
    demux: OggDemuxer,
    theora_serial: Option<i32>,
    theora_eos: bool,
    skeleton_serials: Vec<i32>,
    info: Info,
    comment: Comment,
    setup: Option<SetupInfo>,
    decoder: Option<DecCtx>,
    max_pixels: Option<u64>,
    pp_level: i32,
    sibling_buf: Vec<u8>,
}

impl Default for OgvDecoder {
    fn default() -> Self {
        Self::new()
    }
}

impl OgvDecoder {
    /// Creates a new `.ogv` demuxing decoder with no custom frame-size cap.
    #[must_use]
    pub fn new() -> Self {
        Self {
            demux: OggDemuxer::new(),
            theora_serial: None,
            theora_eos: false,
            skeleton_serials: Vec::new(),
            info: Info::new(),
            comment: Comment::new(),
            setup: None,
            decoder: None,
            max_pixels: None,
            pp_level: 0,
            sibling_buf: Vec::new(),
        }
    }

    /// Creates a new `.ogv` demuxing decoder that refuses to allocate a Theora
    /// decoder if `frame_width * frame_height > max_pixels`.
    #[must_use]
    pub fn with_max_pixels(max_pixels: u64) -> Self {
        Self {
            max_pixels: Some(max_pixels),
            ..Self::new()
        }
    }

    /// Appends raw `.ogv` container bytes to the internal [`OggDemuxer`].
    /// Returns `0` on success, or `-1` if `bytes` exceeds the sync buffer limit.
    pub fn write(&mut self, bytes: &[u8]) -> i32 {
        self.demux.write(bytes)
    }

    /// Exposes a mutable slice of at least `size` bytes at the end of the
    /// internal [`OggDemuxer`] buffer, to be followed by [`wrote`](Self::wrote).
    #[must_use]
    pub fn buffer(&mut self, size: usize) -> Option<&mut [u8]> {
        self.demux.buffer(size)
    }

    /// Commits `bytes` bytes written into [`buffer`](Self::buffer). Returns `0`
    /// on success, or `-1` if `bytes` exceeds the available room.
    pub fn wrote(&mut self, bytes: usize) -> i32 {
        self.demux.wrote(bytes)
    }

    /// Reads up to `chunk_size` bytes from `reader` into the internal
    /// [`OggDemuxer`], automatically marking EOF when `Ok(0)` is returned for
    /// `chunk_size > 0`.
    ///
    /// # Errors
    ///
    /// Returns any I/O error reported by `reader`, or an error if `chunk_size`
    /// exceeds the maximum sync buffer capacity.
    #[cfg(feature = "std")]
    pub fn read_from<R: std::io::Read>(
        &mut self,
        reader: &mut R,
        chunk_size: usize,
    ) -> std::io::Result<usize> {
        self.demux.read_from(reader, chunk_size)
    }

    /// Marks physical end-of-file on the underlying [`OggDemuxer`].
    pub fn mark_eof(&mut self) {
        self.demux.mark_eof();
    }

    /// Resets buffered container pages and stream states (for example before
    /// seeking to a new file offset), keeping the initialized Theora [`DecCtx`].
    pub fn reset(&mut self) {
        self.demux.reset();
        self.theora_eos = false;
    }

    /// Returns a shared reference to the underlying [`OggDemuxer`].
    #[must_use]
    pub fn demuxer(&self) -> &OggDemuxer {
        &self.demux
    }

    /// Returns a mutable reference to the underlying [`OggDemuxer`].
    #[must_use]
    pub fn demuxer_mut(&mut self) -> &mut OggDemuxer {
        &mut self.demux
    }

    /// Returns the Ogg stream serial number of the active Theora stream, once
    /// its identification header has been seen.
    #[must_use]
    pub fn theora_serial(&self) -> Option<i32> {
        self.theora_serial
    }

    /// Returns `true` once all three Theora headers have been read and the
    /// [`DecCtx`] video decoder has been allocated.
    #[must_use]
    pub fn headers_ready(&self) -> bool {
        self.decoder.is_some()
    }

    /// Returns the parsed Theora [`Info`] once the identification header has been
    /// unpacked.
    #[must_use]
    pub fn info(&self) -> Option<&Info> {
        (self.info.frame_width > 0).then_some(&self.info)
    }

    /// Returns the parsed Theora [`Comment`] once the comment header has been
    /// unpacked.
    #[must_use]
    pub fn comment(&self) -> Option<&Comment> {
        self.comment.vendor.is_some().then_some(&self.comment)
    }

    /// Returns the parsed Theora [`SetupInfo`] once the setup header has been
    /// unpacked.
    #[must_use]
    pub fn setup(&self) -> Option<&SetupInfo> {
        self.setup.as_ref()
    }

    /// Returns a shared reference to the active [`DecCtx`], if headers are complete.
    #[must_use]
    pub fn decoder(&self) -> Option<&DecCtx> {
        self.decoder.as_ref()
    }

    /// Returns a mutable reference to the active [`DecCtx`], if headers are complete.
    #[must_use]
    pub fn decoder_mut(&mut self) -> Option<&mut DecCtx> {
        self.decoder.as_mut()
    }

    /// Sets the post-processing level (`0..=7`). May be called either before or
    /// after headers are parsed. Returns `0` on success, or [`crate::TH_EINVAL`]
    /// if `pp_level` is out of range.
    #[must_use]
    pub fn set_pplevel(&mut self, pp_level: i32) -> i32 {
        if !(0..=7).contains(&pp_level) {
            return crate::TH_EINVAL;
        }
        self.pp_level = pp_level;
        if let Some(dec) = self.decoder.as_mut() {
            return dec.set_pplevel(pp_level);
        }
        0
    }

    /// Returns `(pic_width, pic_height)` of the cropped display picture once
    /// headers are parsed.
    #[must_use]
    pub fn picture_dimensions(&self) -> Option<(u32, u32)> {
        self.decoder.as_ref().map(DecCtx::picture_dimensions)
    }

    /// Returns a cropped planar Y'CbCr view of the current decoded picture, or
    /// `None` if headers have not yet completed.
    #[must_use]
    pub fn picture_ycbcr(&self) -> Option<YCbCrBuffer<'_>> {
        self.decoder.as_ref().map(DecCtx::picture_ycbcr)
    }

    /// Converts the cropped display picture of the most recently decoded frame
    /// to packed 24-bit RGB (`R, G, B`) using BT.601 studio-swing tables.
    ///
    /// # Errors
    ///
    /// Returns [`TheoraError::InvalidArgument`] if the decoder is not yet
    /// initialized, if `stride < pic_width * 3`, or if `out` is too small.
    pub fn picture_rgb(&self, out: &mut [u8], stride: usize) -> Result<(), TheoraError> {
        self.decoder
            .as_ref()
            .ok_or(TheoraError::InvalidArgument)?
            .picture_rgb(out, stride)
    }

    /// Converts the cropped display picture of the most recently decoded frame
    /// to packed 32-bit RGBA (`R, G, B, 255`) using BT.601 studio-swing tables.
    ///
    /// # Errors
    ///
    /// Returns [`TheoraError::InvalidArgument`] if the decoder is not yet
    /// initialized, if `stride < pic_width * 4`, or if `out` is too small.
    pub fn picture_rgba(&self, out: &mut [u8], stride: usize) -> Result<(), TheoraError> {
        self.decoder
            .as_ref()
            .ok_or(TheoraError::InvalidArgument)?
            .picture_rgba(out, stride)
    }

    /// Converts the cropped display picture of the most recently decoded frame
    /// to packed 32-bit BGRA (`B, G, R, 255`) using BT.601 studio-swing tables.
    ///
    /// # Errors
    ///
    /// Returns [`TheoraError::InvalidArgument`] if the decoder is not yet
    /// initialized, if `stride < pic_width * 4`, or if `out` is too small.
    pub fn picture_bgra(&self, out: &mut [u8], stride: usize) -> Result<(), TheoraError> {
        self.decoder
            .as_ref()
            .ok_or(TheoraError::InvalidArgument)?
            .picture_bgra(out, stride)
    }

    /// Advances demultiplexing and decoding to the next [`OgvEvent`], or returns
    /// `Ok(None)` when more container bytes are needed.
    ///
    /// # Errors
    ///
    /// Returns a [`TheoraError`] if a Theora header or video packet fails to
    /// unpack, if the stream parameters exceed `max_pixels` or are invalid, or
    /// if frame buffer allocation fails. After a [`TheoraError::BadPacket`] on a
    /// damaged video packet, callers may continue calling `next_event` to decode
    /// subsequent packets.
    pub fn next_event(&mut self) -> Result<Option<OgvEvent<'_>>, TheoraError> {
        enum Step {
            Headers,
            Video {
                granulepos: i64,
                frame: i64,
                time: f64,
                duplicate: bool,
            },
            Sibling {
                serialno: i32,
                b_o_s: i64,
                e_o_s: i64,
                granulepos: i64,
                packetno: i64,
            },
        }

        let step = loop {
            let Some((serialno, out)) = self.demux.next_packet() else {
                return Ok(None);
            };
            let pkt = match out {
                PacketOut::Packet(pkt) => pkt,
                PacketOut::Hole | PacketOut::NeedData => continue,
            };

            if self.skeleton_serials.contains(&serialno) {
                continue;
            }
            if pkt.bos() && pkt.packet.starts_with(b"fishead\0") {
                self.skeleton_serials.push(serialno);
                continue;
            }
            if Some(serialno) != self.theora_serial && pkt.packet.starts_with(b"fisbone\0") {
                continue;
            }

            // Support chained Ogg Theora streams after EOS.
            if self.theora_eos && pkt.bos() && pkt.packet.starts_with(b"\x80theora") {
                self.theora_serial = None;
                self.theora_eos = false;
                self.info.clear();
                self.comment.clear();
                self.setup = None;
                self.decoder = None;
            }

            if self.theora_serial.is_none() && pkt.bos() && pkt.packet.starts_with(b"\x80theora") {
                let ret = decode_headerin(&mut self.info, &mut self.comment, &mut self.setup, &pkt);
                if ret < 0 {
                    return Err(TheoraError::from_code(ret).unwrap_or(TheoraError::BadHeader));
                }
                self.theora_serial = Some(serialno);
                if pkt.eos() {
                    self.theora_eos = true;
                }
                continue;
            }

            if Some(serialno) == self.theora_serial {
                if pkt.eos() {
                    self.theora_eos = true;
                }
                if let Some(dec) = self.decoder.as_mut() {
                    if pkt.granulepos >= 0 {
                        let _ = dec.set_granpos(pkt.granulepos);
                    }
                    let mut granpos = -1;
                    let ret = dec.packetin(&pkt, Some(&mut granpos));
                    if ret < 0 {
                        return Err(TheoraError::from_code(ret).unwrap_or(TheoraError::BadPacket));
                    }
                    let duplicate = ret == TH_DUPFRAME;
                    let frame = dec.granule_frame(granpos);
                    let time = dec.granule_time(granpos);
                    break Step::Video {
                        granulepos: granpos,
                        frame,
                        time,
                        duplicate,
                    };
                }

                let ret = decode_headerin(&mut self.info, &mut self.comment, &mut self.setup, &pkt);
                if ret < 0 {
                    return Err(TheoraError::from_code(ret).unwrap_or(TheoraError::BadHeader));
                }
                if ret == 1 {
                    let setup = self.setup.as_ref().ok_or(TheoraError::BadHeader)?;
                    if let Some(max) = self.max_pixels
                        && u64::from(self.info.frame_width) * u64::from(self.info.frame_height)
                            > max
                    {
                        return Err(TheoraError::InvalidArgument);
                    }
                    let mut dec = DecCtx::try_alloc(&self.info, setup)?;
                    if self.pp_level > 0 {
                        let _ = dec.set_pplevel(self.pp_level);
                    }
                    self.decoder = Some(dec);
                    break Step::Headers;
                }
                continue;
            }

            self.sibling_buf.clear();
            self.sibling_buf.extend_from_slice(pkt.packet);
            break Step::Sibling {
                serialno,
                b_o_s: pkt.b_o_s,
                e_o_s: pkt.e_o_s,
                granulepos: pkt.granulepos,
                packetno: pkt.packetno,
            };
        };

        match step {
            Step::Headers => Ok(Some(OgvEvent::Headers {
                info: &self.info,
                comment: &self.comment,
            })),
            Step::Video {
                granulepos,
                frame,
                time,
                duplicate,
            } => {
                let ycbcr = self.decoder.as_ref().ok_or(TheoraError::Fault)?.ycbcr_out();
                Ok(Some(OgvEvent::VideoFrame {
                    ycbcr,
                    granulepos,
                    frame,
                    time,
                    duplicate,
                }))
            }
            Step::Sibling {
                serialno,
                b_o_s,
                e_o_s,
                granulepos,
                packetno,
            } => Ok(Some(OgvEvent::Packet {
                serialno,
                packet: Packet {
                    packet: &self.sibling_buf,
                    b_o_s,
                    e_o_s,
                    granulepos,
                    packetno,
                },
            })),
        }
    }
}
