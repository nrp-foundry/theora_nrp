//! Cropped picture extraction and ITU-R BT.601 studio-swing Y'CbCr-to-RGB
//! conversion (Theora Specification section 4.3).

use crate::internal::clamp255;
use crate::{TheoraError, YCbCrBuffer};

/// Luma lookup table: `((Y' - 16) * 76_309 + 32_768)` for studio-swing
/// `Y' in [16, 235]` (`255 / 219 * 65_536 ~= 76_309`), including the `+ 0.5`
/// fixed-point rounding bias.
const Y_TABLE: [i32; 256] = {
    let mut table = [0i32; 256];
    let mut i = 0;
    while i < 256 {
        table[i] = (i as i32 - 16) * 76_309 + 32_768;
        i += 1;
    }
    table
};

/// Cr-to-R lookup table: `(Cr - 128) * 104_597` (`255 / 112 * 0.701 * 65_536`).
const CR_TO_R: [i32; 256] = {
    let mut table = [0i32; 256];
    let mut i = 0;
    while i < 256 {
        table[i] = (i as i32 - 128) * 104_597;
        i += 1;
    }
    table
};

/// Cb-to-G lookup table: `(Cb - 128) * -25_675`
/// (`-255 / 112 * 0.886 * (0.114 / 0.587) * 65_536`).
const CB_TO_G: [i32; 256] = {
    let mut table = [0i32; 256];
    let mut i = 0;
    while i < 256 {
        table[i] = (i as i32 - 128) * -25_675;
        i += 1;
    }
    table
};

/// Cr-to-G lookup table: `(Cr - 128) * -53_279`
/// (`-255 / 112 * 0.701 * (0.299 / 0.587) * 65_536`).
const CR_TO_G: [i32; 256] = {
    let mut table = [0i32; 256];
    let mut i = 0;
    while i < 256 {
        table[i] = (i as i32 - 128) * -53_279;
        i += 1;
    }
    table
};

/// Cb-to-B lookup table: `(Cb - 128) * 132_201` (`255 / 112 * 0.886 * 65_536`).
const CB_TO_B: [i32; 256] = {
    let mut table = [0i32; 256];
    let mut i = 0;
    while i < 256 {
        table[i] = (i as i32 - 128) * 132_201;
        i += 1;
    }
    table
};

#[inline(always)]
fn write_pixel<const BPP: usize, const R: usize, const G: usize, const B: usize>(
    dst: &mut [u8],
    y: u8,
    dr: i32,
    dg: i32,
    db: i32,
) {
    let yv = Y_TABLE[usize::from(y)];
    dst[R] = clamp255((yv + dr) >> 16);
    dst[G] = clamp255((yv + dg) >> 16);
    dst[B] = clamp255((yv + db) >> 16);
    if BPP == 4 {
        dst[3] = 255;
    }
}

/// Converts the cropped picture region `(pic_x, top_pic_y, pic_width, pic_height)`
/// of `planes` into packed RGB / RGBA / BGRA pixels.
#[allow(clippy::similar_names)]
pub(crate) fn convert_picture<const BPP: usize, const R: usize, const G: usize, const B: usize>(
    planes: &YCbCrBuffer<'_>,
    pixel_fmt: usize,
    pic_x: u32,
    top_pic_y: u32,
    pic_width: u32,
    pic_height: u32,
    out: &mut [u8],
    stride: usize,
) -> Result<(), TheoraError> {
    if pic_width == 0 || pic_height == 0 {
        return Ok(());
    }
    let width = pic_width as usize;
    let height = pic_height as usize;
    let min_stride = width.checked_mul(BPP).ok_or(TheoraError::InvalidArgument)?;
    if stride < min_stride {
        return Err(TheoraError::InvalidArgument);
    }
    let needed = (height - 1)
        .checked_mul(stride)
        .and_then(|n| n.checked_add(min_stride))
        .ok_or(TheoraError::InvalidArgument)?;
    if out.len() < needed {
        return Err(TheoraError::InvalidArgument);
    }

    let hdec = usize::from(pixel_fmt & 1 == 0);
    let vdec = usize::from(pixel_fmt & 2 == 0);
    let y_plane = &planes[0];
    let cb_plane = &planes[1];
    let cr_plane = &planes[2];
    let y_stride = y_plane.stride as usize;
    let cb_stride = cb_plane.stride as usize;
    let cr_stride = cr_plane.stride as usize;
    let fx0 = pic_x as usize;
    let fy0 = top_pic_y as usize;

    for py in 0..height {
        let fy = fy0 + py;
        let cy = fy >> vdec;
        let y_row = &y_plane.data[fy * y_stride + fx0..fy * y_stride + fx0 + width];
        let cb_row = &cb_plane.data[cy * cb_stride..];
        let cr_row = &cr_plane.data[cy * cr_stride..];
        let dst_row = &mut out[py * stride..py * stride + min_stride];

        if hdec == 0 {
            let cb_sub = &cb_row[fx0..fx0 + width];
            let cr_sub = &cr_row[fx0..fx0 + width];
            for px in 0..width {
                let cb = usize::from(cb_sub[px]);
                let cr = usize::from(cr_sub[px]);
                write_pixel::<BPP, R, G, B>(
                    &mut dst_row[px * BPP..px * BPP + BPP],
                    y_row[px],
                    CR_TO_R[cr],
                    CB_TO_G[cb] + CR_TO_G[cr],
                    CB_TO_B[cb],
                );
            }
        } else {
            let mut px = 0usize;
            let mut cx = fx0 >> 1;
            // If `pic_x` is odd, the first luma pixel sits on the right half of `cx`.
            if fx0 & 1 != 0 {
                let cb = usize::from(cb_row[cx]);
                let cr = usize::from(cr_row[cx]);
                write_pixel::<BPP, R, G, B>(
                    &mut dst_row[..BPP],
                    y_row[0],
                    CR_TO_R[cr],
                    CB_TO_G[cb] + CR_TO_G[cr],
                    CB_TO_B[cb],
                );
                px = 1;
                cx += 1;
            }
            let pairs = (width - px) >> 1;
            let cb_sub = &cb_row[cx..cx + pairs];
            let cr_sub = &cr_row[cx..cx + pairs];
            for i in 0..pairs {
                let cb = usize::from(cb_sub[i]);
                let cr = usize::from(cr_sub[i]);
                let dr = CR_TO_R[cr];
                let dg = CB_TO_G[cb] + CR_TO_G[cr];
                let db = CB_TO_B[cb];
                let out_pair = &mut dst_row[px * BPP..px * BPP + 2 * BPP];
                write_pixel::<BPP, R, G, B>(&mut out_pair[..BPP], y_row[px], dr, dg, db);
                write_pixel::<BPP, R, G, B>(&mut out_pair[BPP..2 * BPP], y_row[px + 1], dr, dg, db);
                px += 2;
            }
            if px < width {
                let cb = usize::from(cb_row[cx + pairs]);
                let cr = usize::from(cr_row[cx + pairs]);
                write_pixel::<BPP, R, G, B>(
                    &mut dst_row[px * BPP..px * BPP + BPP],
                    y_row[px],
                    CR_TO_R[cr],
                    CB_TO_G[cb] + CR_TO_G[cr],
                    CB_TO_B[cb],
                );
            }
        }
    }
    Ok(())
}
