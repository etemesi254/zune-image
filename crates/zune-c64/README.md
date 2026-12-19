## zune-c64

A decoder for Commodore 64 bitmap pictures.

This is part of the `zune-image` family of crates.

| Format              | Extensions          | Bytes                  | Mode       |
|---------------------|---------------------|------------------------|------------|
| Koala Painter       | `koa`, `kla`, `gig` | 10001, 10003, 10006    | multicolor |
| Advanced Art Studio | `ocp`, `mpi`, `mpic`| 10018                  | multicolor |
| Art Studio          | `aas`, `art`, `hpi` | 9002, 9003, 9009       | hires      |
| Doodle              | `dd`, `ddp`         | 9026, 9217, 9218, 9346 | hires      |

The files have no header, so the format is told apart by the file length. The
layouts follow [RECOIL](https://recoil.sourceforge.net).

Pictures come out as 320 by 200 RGB, with multicolor pixels doubled in width,
in Philip "Pepto" Timmermann's palette.

Not supported: compressed variants (`gg`, `jj`), FLI and interlaced pictures,
and encoding.

### Usage
```rust
use zune_core::bytestream::ZCursor;
use zune_c64::C64Decoder;

let file = std::fs::read("picture.koa").unwrap();
let mut decoder = C64Decoder::new(ZCursor::new(&file));
let rgb = decoder.decode().unwrap();
```

### License
This project is triple-licensed under MIT, Zlib and Apache 2.0.
