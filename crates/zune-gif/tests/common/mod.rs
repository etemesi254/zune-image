//! Helpers shared by the integration tests: the test images, and the `gif`
//! crate with a compositor written from the GIF89a spec as the reference.
#![allow(dead_code)]

use std::path::{Path, PathBuf};

pub fn test_images() -> Vec<PathBuf> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../test-images/gif");
    let mut files: Vec<PathBuf> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "gif"))
        .collect();
    files.sort();
    assert!(files.len() >= 8);
    files
}

/// A frame as the `gif` crate decodes it
pub struct RefFrame {
    pub left:        usize,
    pub top:         usize,
    pub width:       usize,
    pub height:      usize,
    pub delay:       u16,
    pub disposal:    u8,
    pub transparent: Option<u8>,
    pub palette:     Vec<[u8; 3]>,
    pub indices:     Vec<u8>
}

pub fn reference_frames(data: &[u8]) -> (usize, usize, Vec<RefFrame>, gif::Repeat) {
    let mut options = gif::DecodeOptions::new();
    options.set_color_output(gif::ColorOutput::Indexed);
    let mut decoder = options.read_info(data).unwrap();
    let (w, h) = (usize::from(decoder.width()), usize::from(decoder.height()));
    let global: Vec<[u8; 3]> = decoder
        .global_palette()
        .unwrap_or(&[])
        .chunks_exact(3)
        .map(|c| [c[0], c[1], c[2]])
        .collect();
    let mut frames = Vec::new();
    while let Some(f) = decoder.read_next_frame().unwrap() {
        let palette = match &f.palette {
            Some(p) => p.chunks_exact(3).map(|c| [c[0], c[1], c[2]]).collect(),
            None => global.clone()
        };
        frames.push(RefFrame {
            left: usize::from(f.left),
            top: usize::from(f.top),
            width: usize::from(f.width),
            height: usize::from(f.height),
            delay: f.delay,
            disposal: f.dispose as u8,
            transparent: f.transparent,
            palette,
            indices: f.buffer.to_vec()
        });
    }
    let repeat = decoder.repeat();
    (w, h, frames, repeat)
}

/// Composite the reference frames as the GIF89a spec and browsers do: the
/// canvas starts transparent, Background clears the frame's area to
/// transparent, Previous restores what was under the frame.
pub fn reference_canvases(w: usize, h: usize, frames: &[RefFrame]) -> Vec<Vec<u8>> {
    let mut canvas = vec![0_u8; w * h * 4];
    let mut out = Vec::new();
    let mut dispose: Option<(usize, usize, usize, usize, u8, Vec<u8>)> = None;
    for f in frames {
        if let Some((x, y, fw, fh, disposal, saved)) = dispose.take() {
            match disposal {
                2 => {
                    for yy in y..(y + fh).min(h) {
                        for xx in x..(x + fw).min(w) {
                            canvas[(yy * w + xx) * 4..][..4].fill(0);
                        }
                    }
                }
                3 => canvas = saved,
                _ => {}
            }
        }
        let saved = canvas.clone();
        for yy in 0..f.height {
            for xx in 0..f.width {
                let (cx, cy) = (f.left + xx, f.top + yy);
                let i = f.indices[yy * f.width + xx];
                if cx >= w || cy >= h || Some(i) == f.transparent {
                    continue;
                }
                let c = f.palette.get(usize::from(i)).copied().unwrap_or([0, 0, 0]);
                canvas[(cy * w + cx) * 4..][..4].copy_from_slice(&[c[0], c[1], c[2], 255]);
            }
        }
        out.push(canvas.clone());
        dispose = Some((f.left, f.top, f.width, f.height, f.disposal, saved));
    }
    out
}

pub fn test_image(name: &str) -> Vec<u8> {
    let path = test_images().into_iter().find(|p| p.ends_with(name)).unwrap();
    std::fs::read(path).unwrap()
}
