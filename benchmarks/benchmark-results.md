# Criterion benchmark results

## Benchmarks

| Benchmark | Library | Darwin Time | Darwin Throughput | Darwin Comparison |
|:--------|:------|:----------|:----------------|:----------------|
| **HEIF Decoding** | heic | 108.9 ms | 25.26 MiB/s | 2.57× slower |
|  | heic: zune-heif (hardware decoder) | 42.38 ms | 64.90 MiB/s | **Winner** |
|  | heic: zune-heif (software decoder) | 83.97 ms | 32.75 MiB/s | 1.98× slower |

## Deflate

| Benchmark | Library | Darwin Time | Darwin Throughput | Darwin Comparison |
|:--------|:------|:----------|:----------------|:----------------|
| **enwiki zlib encoding** | fdeflate | 47.46 ms | 862.7 MiB/s | **Winner** |
|  | flate2 | 761.0 ms | 53.81 MiB/s | 16.03× slower |
|  | libdeflate | 374.5 ms | 109.3 MiB/s | 7.89× slower |
|  | zune-inflate | 506.1 ms | 80.90 MiB/s | 10.66× slower |
| **zlib encoding-png data** | fdeflate | 52.36 ms | 604.3 MiB/s | **Winner** |
|  | flate2 | 1.90 s | 16.69 MiB/s | 36.22× slower |
|  | libdeflate | 462.2 ms | 68.47 MiB/s | 8.83× slower |
|  | zune-inflate | 567.0 ms | 55.81 MiB/s | 10.83× slower |

## Gif

| Benchmark | Library | Darwin Time | Darwin Throughput | Darwin Comparison |
|:--------|:------|:----------|:----------------|:----------------|
| **decode animation 200x120, 30 frames with own palettes** | gif (indices only) | 2.74 ms | 150.0 MiB/s | 1.53× slower |
|  | image-rs/gif | 4.31 ms | 95.53 MiB/s | 2.40× slower |
|  | zune-gif | 1.79 ms | 229.7 MiB/s | **Winner** |
| **decode animation 240x240, 60 partial frames** | gif (indices only) | 480.8 µs | 209.0 MiB/s | 1.49× slower |
|  | image-rs/gif | 4.30 ms | 23.35 MiB/s | 13.34× slower |
|  | zune-gif | 322.6 µs | 311.6 MiB/s | **Winner** |
| **decode animation 64x64, 120 frames** | gif (indices only) | 599.1 µs | 39.96 MiB/s | 2.61× slower |
|  | image-rs/gif | 1.52 ms | 15.79 MiB/s | 6.61× slower |
|  | zune-gif | 229.2 µs | 104.4 MiB/s | **Winner** |
| **decode photo 640x457, dithered** | gif (indices only) | 1.17 ms | 159.3 MiB/s | 1.54× slower |
|  | image-rs/gif | 1.69 ms | 110.0 MiB/s | 2.23× slower |
|  | zune-gif | 758.7 µs | 245.8 MiB/s | **Winner** |
| **decode photo 640x457, interlaced** | gif (indices only) | 1.10 ms | 152.7 MiB/s | 1.54× slower |
|  | image-rs/gif | 1.67 ms | 100.8 MiB/s | 2.33× slower |
|  | zune-gif | 714.8 µs | 234.9 MiB/s | **Winner** |
| **decode screen content 800x450** | gif (indices only) | 474.0 µs | 43.73 MiB/s | 2.00× slower |
|  | image-rs/gif | 1.12 ms | 18.55 MiB/s | 4.70× slower |
|  | zune-gif | 237.5 µs | 87.27 MiB/s | **Winner** |
| **encode 256 color photo 640x457** | gif | 14.38 ms | 58.20 MiB/s | 4.97× slower |
|  | zune-gif | 2.89 ms | 289.3 MiB/s | **Winner** |
| **encode animation 240x240, 60 frames** | gif | 171.5 ms | 57.65 MiB/s | 18.40× slower |
|  | zune-gif | 9.32 ms | 1.04 GiB/s | **Winner** |
| **encode true color photo 605x806** | gif | 49.72 ms | 28.06 MiB/s | 4.94× slower |
|  | zune-gif | 10.07 ms | 138.6 MiB/s | **Winner** |

## Hdr

| Benchmark | Library | Darwin Time | Darwin Throughput | Darwin Comparison |
|:--------|:------|:----------|:----------------|:----------------|
| **io** | hdr: file io | 5.10 ms | 251.1 MiB/s | 2.76× slower |
|  | hdr: in-memory io | 1.85 ms | 693.8 MiB/s | **Winner** |
| **Simple decode(memorial-hdr)** | image-rs/hdr | 1.08 ms | 1.16 GiB/s | **Winner** |
|  | zune-image/hdr | 6.17 ms | 207.5 MiB/s | 5.71× slower |

## Imageprocs

| Benchmark | Library | Darwin Time | Darwin Throughput | Darwin Comparison |
|:--------|:------|:----------|:----------------|:----------------|
| **affine-transform (45 degrees rotation)** | libvips | 46.77 ms | 25.98 MiB/s | **Winner** |
|  | zune-image | 119.7 ms | 10.15 MiB/s | 2.56× slower |
| **flip-horizontal** | libvips | 8.22 ms | 147.8 MiB/s | 1.47× slower |
|  | zune-image | 5.58 ms | 217.9 MiB/s | **Winner** |
| **flip-vertical** | libvips | 4.94 ms | 246.0 MiB/s | **Winner** |
|  | zune-image | 5.56 ms | 218.5 MiB/s | 1.13× slower |
| **gamma** | libvips | 9.24 ms | 131.5 MiB/s | 1.074× slower |
|  | zune-image | 8.61 ms | 141.2 MiB/s | **Winner** |
| **gaussian blur** | image-rs | 218.1 ms | 5.57 MiB/s | 8.13× slower |
|  | vips | 26.82 ms | 45.31 MiB/s | **Winner** |
|  | zune-image | 29.33 ms | 41.43 MiB/s | 1.094× slower |
| **gaussian blur - fast approximation** | libblur (interleaved mode (3 channels)) | 20.89 ms | 58.18 MiB/s | **Winner** |
|  | libblur (planar mode 3 passes) | 36.62 ms | 33.19 MiB/s | 1.75× slower |
|  | zune-image | 23.67 ms | 51.33 MiB/s | 1.13× slower |
| **invert** | libvips | 7.80 ms | 155.7 MiB/s | 1.39× slower |
|  | zune-image | 5.61 ms | 216.5 MiB/s | **Winner** |
| **median blur** | libblur | 726.5 ms | 1.67 MiB/s | **Winner** |
|  | zune-image | 877.9 ms | 1.38 MiB/s | 1.21× slower |
| **premultiply** | libvips | 21.98 ms | 55.28 MiB/s | 5.32× slower |
|  | zune-image | 4.13 ms | 294.1 MiB/s | **Winner** |
| **resize - lanczos-kernel** | fir | 27.07 ms | 44.89 MiB/s | 1.87× slower |
|  | image-rs | 729.7 ms | 1.67 MiB/s | 50.40× slower |
|  | vips | 14.48 ms | 83.93 MiB/s | **Winner** |
|  | zune-image | 40.29 ms | 30.16 MiB/s | 2.78× slower |
| **resize - mitchell** | fir | 29.65 ms | 40.99 MiB/s | 2.52× slower |
|  | image-rs | 726.7 ms | 1.67 MiB/s | 61.70× slower |
|  | vips | 11.78 ms | 103.2 MiB/s | **Winner** |
|  | zune-image | 36.60 ms | 33.20 MiB/s | 3.11× slower |
| **resize-linear-kernel** | fir | 27.01 ms | 44.99 MiB/s | 2.87× slower |
|  | image-rs | 468.3 ms | 2.59 MiB/s | 49.70× slower |
|  | vips | 9.42 ms | 129.0 MiB/s | **Winner** |
|  | zune-image | 37.34 ms | 32.55 MiB/s | 3.96× slower |
| **rotate 180** | libvips | 9.22 ms | 131.8 MiB/s | 1.58× slower |
|  | zune-image | 5.84 ms | 208.0 MiB/s | **Winner** |
| **rotate 90** | image-rs | 145.9 ms | 8.33 MiB/s | 9.18× slower |
|  | vips | 15.89 ms | 76.47 MiB/s | **Winner** |
|  | zune-image | 25.76 ms | 47.17 MiB/s | 1.62× slower |
| **sobel** | libvips | 29.30 ms | 41.47 MiB/s | 1.79× slower |
|  | zune-image | 16.34 ms | 74.36 MiB/s | **Winner** |
| **transpose** | zune-image | 15.34 ms | 79.24 MiB/s | **Winner** |

## Inflate

| Benchmark | Library | Darwin Time | Darwin Throughput | Darwin Comparison |
|:--------|:------|:----------|:----------------|:----------------|
| **enwiki zlib decoding** | fdeflate | 61.23 ms | 217.5 MiB/s | 1.61× slower |
|  | flate/zlib-ng | 119.8 ms | 111.1 MiB/s | 3.16× slower |
|  | libdeflate | 37.93 ms | 351.1 MiB/s | **Winner** |
|  | zune-inflate | 74.14 ms | 179.6 MiB/s | 1.95× slower |
| **gzip decoding, image-rs rustdoc json** | flate/zlib-ng | 3.94 ms | 101.7 MiB/s | 2.25× slower |
|  | libdeflate | 1.75 ms | 228.8 MiB/s | **Winner** |
|  | zune-inflate | 4.35 ms | 92.17 MiB/s | 2.48× slower |
| **gzip decoding, tokio-rs source code** | flate/zlib-ng | 35.38 ms | 359.3 MiB/s | 1.61× slower |
|  | libdeflate | 21.98 ms | 578.4 MiB/s | **Winner** |
|  | zune-inflate | 41.24 ms | 308.3 MiB/s | 1.88× slower |
| **zlib decoding-png zlib** | fdeflate | 56.62 ms | 208.3 MiB/s | 1.58× slower |
|  | flate/zlib-ng | 101.0 ms | 116.7 MiB/s | 2.82× slower |
|  | libdeflate | 35.85 ms | 329.0 MiB/s | **Winner** |
|  | zune-inflate | 73.34 ms | 160.9 MiB/s | 2.05× slower |

## Jpeg

| Benchmark | Library | Darwin Time | Darwin Throughput | Darwin Comparison |
|:--------|:------|:----------|:----------------|:----------------|
| **converted scanline output** | 64-row caller storage | 31.97 ms | 30.57 MiB/s | 1.055× slower |
|  | full decode output | 30.31 ms | 32.24 MiB/s | **Winner** |
|  | one-row caller storage | 33.25 ms | 29.39 MiB/s | 1.097× slower |
| **DRI / Restart markers** | incremental resume | 2.29 ms | 59.64 MiB/s | 1.027× slower |
|  | one-shot | 2.23 ms | 61.25 MiB/s | **Winner** |
| **Grayscale decoding** | mozjpeg | 28.40 ms | 42.78 MiB/s | 1.014× slower |
|  | zune-jpeg | 28.01 ms | 43.39 MiB/s | **Winner** |
| **Horizontal Sub Sampling** | mozjpeg | 61.98 ms | 17.29 MiB/s | 1.28× slower |
|  | zune-jpeg | 48.28 ms | 22.19 MiB/s | **Winner** |
| **HV sampling** | mozjpeg | 36.26 ms | 26.95 MiB/s | 1.20× slower |
|  | zune-jpeg | 30.11 ms | 32.45 MiB/s | **Winner** |
| **Incremental mode checkpoints** | first retry incremental-mode | 31.18 ms | 31.34 MiB/s | 1.009× slower |
|  | first retry strict-mode | 53.87 ms | 18.14 MiB/s | 1.74× slower |
|  | one-shot default | 30.90 ms | 31.62 MiB/s | **Winner** |
|  | one-shot incremental-mode | 31.58 ms | 30.95 MiB/s | 1.022× slower |
| **No sampling Baseline decode** | mozjpeg | 52.77 ms | 23.03 MiB/s | 1.57× slower |
|  | zune-jpeg | 33.67 ms | 36.09 MiB/s | **Winner** |
| **No sampling Progressive decoding** | mozjpeg | 123.7 ms | 10.70 MiB/s | 1.42× slower |
|  | zune-jpeg | 87.07 ms | 15.20 MiB/s | **Winner** |
| **Progressive Horizontal Sub Sampling** | mozjpeg | 97.93 ms | 11.81 MiB/s | 1.36× slower |
|  | zune-jpeg | 72.14 ms | 16.03 MiB/s | **Winner** |
| **Progressive HV sampling** | mozjpeg | 98.08 ms | 11.68 MiB/s | 1.42× slower |
|  | zune-jpeg | 68.90 ms | 16.63 MiB/s | **Winner** |
| **Progressive Vertical sub sampling** | mozjpeg | 96.18 ms | 11.92 MiB/s | 1.39× slower |
|  | zune-jpeg | 69.41 ms | 16.51 MiB/s | **Winner** |
| **raw iMCU-row output** | baseline | 22.03 ms | — | **Winner** |
|  | progressive | 83.03 ms | — | 3.77× slower |
| **Vertical sub sampling** | mozjpeg | 57.22 ms | 18.63 MiB/s | 1.20× slower |
|  | zune-jpeg | 47.50 ms | 22.45 MiB/s | **Winner** |
| **zune-jpeg Intrinsics** | intrinsics | 34.47 ms | 35.25 MiB/s | **Winner** |
|  | no intrinsics | 50.69 ms | 23.97 MiB/s | 1.47× slower |

## Png

| Benchmark | Library | Darwin Time | Darwin Throughput | Darwin Comparison |
|:--------|:------|:----------|:----------------|:----------------|
| **PNG decoding  16 bpp** | image-rs/png | 170.4 ms | 45.06 MiB/s | 1.88× slower |
|  | zune-png | 90.66 ms | 84.72 MiB/s | **Winner** |
| **PNG decoding baseline** | image-rs/png | 151.1 ms | 39.67 MiB/s | 1.95× slower |
|  | zune-png | 77.30 ms | 77.52 MiB/s | **Winner** |
| **PNG decoding interlaced 8bpp** | image-rs/png | 236.3 ms | 42.68 MiB/s | 2.73× slower |
|  | zune-png | 86.58 ms | 116.5 MiB/s | **Winner** |
| **PNG decoding palette image** | image-rs/png | 29.31 ms | 177.8 MiB/s | 1.18× slower |
|  | zune-png | 24.89 ms | 209.4 MiB/s | **Winner** |

## Qoi

| Benchmark | Library | Darwin Time | Darwin Throughput | Darwin Comparison |
|:--------|:------|:----------|:----------------|:----------------|
| **Simple decode** | rapid-qoi | 3.93 ms | 368.8 MiB/s | **Winner** |
|  | zune-qoi | 7.20 ms | 201.5 MiB/s | 1.83× slower |

## Tiff

| Benchmark | Library | Darwin Time | Darwin Throughput | Darwin Comparison |
|:--------|:------|:----------|:----------------|:----------------|
| **decode photo 2500x1786, 16 bit, Deflate** | tiff | 75.01 ms | 340.6 MiB/s | 11.13× slower |
|  | zune-tiff, 1 thread | 24.78 ms | 1.01 GiB/s | 3.68× slower |
|  | zune-tiff, 4 threads | 6.74 ms | 3.70 GiB/s | **Winner** |
| **decode photo 2500x1786, 8 bit, Deflate** | tiff | 54.94 ms | 232.5 MiB/s | 9.46× slower |
|  | zune-tiff, 1 thread | 20.72 ms | 616.7 MiB/s | 3.57× slower |
|  | zune-tiff, 4 threads | 5.81 ms | 2.15 GiB/s | **Winner** |
| **decode photo 2500x1786, 8 bit, LZW** | tiff | 55.57 ms | 229.9 MiB/s | 10.20× slower |
|  | zune-tiff, 1 thread | 19.66 ms | 649.8 MiB/s | 3.61× slower |
|  | zune-tiff, 4 threads | 5.45 ms | 2.29 GiB/s | **Winner** |
| **decode photo 2500x1786, 8 bit, uncompressed** | tiff | 278.4 µs | 44.80 GiB/s | 1.033× slower |
|  | zune-tiff, 1 thread | 285.2 µs | 43.74 GiB/s | 1.058× slower |
|  | zune-tiff, 4 threads | 269.5 µs | 46.29 GiB/s | **Winner** |
| **decode photo 2500x1786, float, Deflate** | tiff | 244.0 ms | 209.4 MiB/s | 7.61× slower |
|  | zune-tiff, 1 thread | 111.9 ms | 456.8 MiB/s | 3.49× slower |
|  | zune-tiff, 4 threads | 32.05 ms | 1.56 GiB/s | **Winner** |
| **encode photo 2500x1786, Deflate** | tiff | 520.5 ms | 24.54 MiB/s | 11.44× slower |
|  | zune-tiff, 1 thread | 261.3 ms | 48.89 MiB/s | 5.74× slower |
|  | zune-tiff, 4 threads | 45.51 ms | 280.7 MiB/s | **Winner** |
| **encode photo 2500x1786, LZW** | tiff | 156.0 ms | 81.87 MiB/s | 6.84× slower |
|  | zune-tiff, 1 thread | 81.75 ms | 156.3 MiB/s | 3.59× slower |
|  | zune-tiff, 4 threads | 22.80 ms | 560.2 MiB/s | **Winner** |

