# Criterion benchmark results

## Benchmarks

| Benchmark         | Library                            | Darwin Time | Darwin Throughput | Darwin Comparison |
|:------------------|:-----------------------------------|:------------|:------------------|:------------------|
| **HEIF Decoding** | heic                               | 109.4 ms    | 25.13 MiB/s       | 2.39× slower      |
|                   | heic: zune-heif (hardware decoder) | 45.80 ms    | 60.05 MiB/s       | **Winner**        |
|                   | heic: zune-heif (software decoder) | 88.68 ms    | 31.02 MiB/s       | 1.94× slower      |

## Deflate

| Benchmark                  | Library      | Darwin Time | Darwin Throughput | Darwin Comparison |
|:---------------------------|:-------------|:------------|:------------------|:------------------|
| **enwiki zlib encoding**   | fdeflate     | 48.60 ms    | 842.4 MiB/s       | **Winner**        |
|                            | flate2       | 747.5 ms    | 54.77 MiB/s       | 15.38× slower     |
|                            | libdeflate   | 672.3 ms    | 60.90 MiB/s       | 13.83× slower     |
|                            | zune-inflate | 884.7 ms    | 46.28 MiB/s       | 18.20× slower     |
| **zlib encoding-png data** | fdeflate     | 52.51 ms    | 602.6 MiB/s       | **Winner**        |
|                            | flate2       | 7.69 s      | 4.12 MiB/s        | 146.41× slower    |
|                            | libdeflate   | 3.98 s      | 7.95 MiB/s        | 75.81× slower     |
|                            | zune-inflate | 4.63 s      | 6.83 MiB/s        | 88.18× slower     |

## Gif

| Benchmark                                                 | Library                | Darwin Time | Darwin Throughput | Darwin Comparison |
|:----------------------------------------------------------|:-----------------------|:------------|:------------------|:------------------|
| **decode animation 200x120, 30 frames with own palettes** | gif (indices only)     | 2.73 ms     | 150.6 MiB/s       | 1.51× slower      |
|                                                           | image-rs/gif           | 4.33 ms     | 95.11 MiB/s       | 2.40× slower      |
|                                                           | stb_image (all frames) | 3.73 ms     | 110.2 MiB/s       | 2.07× slower      |
|                                                           | stb_image (frame loop) | 3.75 ms     | 109.7 MiB/s       | 2.08× slower      |
|                                                           | zune-gif               | 1.81 ms     | 227.9 MiB/s       | **Winner**        |
| **decode animation 240x240, 60 partial frames**           | gif (indices only)     | 471.1 µs    | 213.4 MiB/s       | 1.39× slower      |
|                                                           | image-rs/gif           | 4.34 ms     | 23.17 MiB/s       | 12.77× slower     |
|                                                           | stb_image (all frames) | 1.17 ms     | 85.61 MiB/s       | 3.46× slower      |
|                                                           | stb_image (frame loop) | 799.1 µs    | 125.8 MiB/s       | 2.35× slower      |
|                                                           | zune-gif               | 339.8 µs    | 295.8 MiB/s       | **Winner**        |
| **decode animation 64x64, 120 frames**                    | gif (indices only)     | 587.4 µs    | 40.75 MiB/s       | 2.53× slower      |
|                                                           | image-rs/gif           | 1.46 ms     | 16.41 MiB/s       | 6.28× slower      |
|                                                           | stb_image (all frames) | 1.95 ms     | 12.25 MiB/s       | 8.41× slower      |
|                                                           | stb_image (frame loop) | 1.90 ms     | 12.57 MiB/s       | 8.19× slower      |
|                                                           | zune-gif               | 232.3 µs    | 103.0 MiB/s       | **Winner**        |
| **decode photo 640x457, dithered**                        | gif (indices only)     | 1.17 ms     | 159.0 MiB/s       | 1.50× slower      |
|                                                           | image-rs/gif           | 1.71 ms     | 109.0 MiB/s       | 2.18× slower      |
|                                                           | stb_image (all frames) | 2.00 ms     | 93.05 MiB/s       | 2.56× slower      |
|                                                           | stb_image (frame loop) | 1.83 ms     | 101.9 MiB/s       | 2.33× slower      |
|                                                           | zune-gif               | 783.9 µs    | 237.9 MiB/s       | **Winner**        |
| **decode photo 640x457, interlaced**                      | gif (indices only)     | 1.13 ms     | 148.7 MiB/s       | 1.56× slower      |
|                                                           | image-rs/gif           | 1.68 ms     | 100.2 MiB/s       | 2.31× slower      |
|                                                           | stb_image (all frames) | 1.87 ms     | 90.00 MiB/s       | 2.57× slower      |
|                                                           | stb_image (frame loop) | 1.97 ms     | 85.19 MiB/s       | 2.72× slower      |
|                                                           | zune-gif               | 724.8 µs    | 231.7 MiB/s       | **Winner**        |
| **decode screen content 800x450**                         | gif (indices only)     | 489.1 µs    | 42.38 MiB/s       | 2.09× slower      |
|                                                           | image-rs/gif           | 1.13 ms     | 18.29 MiB/s       | 4.83× slower      |
|                                                           | stb_image (all frames) | 1.60 ms     | 12.98 MiB/s       | 6.81× slower      |
|                                                           | stb_image (frame loop) | 1.55 ms     | 13.39 MiB/s       | 6.60× slower      |
|                                                           | zune-gif               | 234.5 µs    | 88.39 MiB/s       | **Winner**        |
| **encode 256 color photo 640x457**                        | gif                    | 14.50 ms    | 57.70 MiB/s       | 4.95× slower      |
|                                                           | zune-gif               | 2.93 ms     | 285.4 MiB/s       | **Winner**        |
| **encode animation 240x240, 60 frames**                   | gif                    | 171.3 ms    | 57.72 MiB/s       | 18.00× slower     |
|                                                           | zune-gif               | 9.51 ms     | 1.01 GiB/s        | **Winner**        |
| **encode true color photo 605x806**                       | gif                    | 50.66 ms    | 27.54 MiB/s       | 5.01× slower      |
|                                                           | zune-gif               | 10.11 ms    | 138.0 MiB/s       | **Winner**        |

## Hdr

| Benchmark                       | Library           | Darwin Time | Darwin Throughput | Darwin Comparison |
|:--------------------------------|:------------------|:------------|:------------------|:------------------|
| **io**                          | hdr: file io      | 5.13 ms     | 249.7 MiB/s       | 2.78× slower      |
|                                 | hdr: in-memory io | 1.85 ms     | 693.9 MiB/s       | **Winner**        |
| **Simple decode(memorial-hdr)** | image-rs/hdr      | 883.9 µs    | 1.42 GiB/s        | **Winner**        |
|                                 | zune-image/hdr    | 5.12 ms     | 250.2 MiB/s       | 5.79× slower      |

## Imageprocs

| Benchmark                                  | Library                                 | Darwin Time | Darwin Throughput | Darwin Comparison |
|:-------------------------------------------|:----------------------------------------|:------------|:------------------|:------------------|
| **affine-transform (45 degrees rotation)** | libvips                                 | 45.95 ms    | 26.45 MiB/s       | **Winner**        |
|                                            | zune-image                              | 117.7 ms    | 10.33 MiB/s       | 2.56× slower      |
| **flip-horizontal**                        | libvips                                 | 8.71 ms     | 139.5 MiB/s       | 1.77× slower      |
|                                            | zune-image                              | 4.92 ms     | 247.2 MiB/s       | **Winner**        |
| **flip-vertical**                          | libvips                                 | 5.01 ms     | 242.5 MiB/s       | 1.021× slower     |
|                                            | zune-image                              | 4.91 ms     | 247.6 MiB/s       | **Winner**        |
| **gamma**                                  | libvips                                 | 9.16 ms     | 132.7 MiB/s       | 1.18× slower      |
|                                            | zune-image                              | 7.79 ms     | 156.0 MiB/s       | **Winner**        |
| **gaussian blur**                          | image-rs                                | 219.4 ms    | 5.54 MiB/s        | 8.57× slower      |
|                                            | vips                                    | 25.59 ms    | 47.49 MiB/s       | **Winner**        |
|                                            | zune-image                              | 27.36 ms    | 44.41 MiB/s       | 1.069× slower     |
| **gaussian blur - fast approximation**     | libblur (interleaved mode (3 channels)) | 20.69 ms    | 58.74 MiB/s       | **Winner**        |
|                                            | libblur (planar mode 3 passes)          | 36.66 ms    | 33.15 MiB/s       | 1.77× slower      |
|                                            | zune-image                              | 23.91 ms    | 50.81 MiB/s       | 1.16× slower      |
| **invert**                                 | libvips                                 | 6.69 ms     | 181.8 MiB/s       | 1.38× slower      |
|                                            | zune-image                              | 4.83 ms     | 251.4 MiB/s       | **Winner**        |
| **median blur**                            | libblur                                 | 769.9 ms    | 1.58 MiB/s        | **Winner**        |
|                                            | zune-image                              | 907.4 ms    | 1.34 MiB/s        | 1.18× slower      |
| **premultiply**                            | libvips                                 | 18.10 ms    | 67.14 MiB/s       | 5.32× slower      |
|                                            | zune-image                              | 3.40 ms     | 357.3 MiB/s       | **Winner**        |
| **resize - lanczos-kernel**                | fir                                     | 26.98 ms    | 45.04 MiB/s       | 1.96× slower      |
|                                            | image-rs                                | 722.6 ms    | 1.68 MiB/s        | 52.44× slower     |
|                                            | vips                                    | 13.78 ms    | 88.19 MiB/s       | **Winner**        |
|                                            | zune-image                              | 59.62 ms    | 20.38 MiB/s       | 4.33× slower      |
| **resize - mitchell**                      | fir                                     | 28.98 ms    | 41.94 MiB/s       | 2.47× slower      |
|                                            | image-rs                                | 728.4 ms    | 1.67 MiB/s        | 61.98× slower     |
|                                            | vips                                    | 11.75 ms    | 103.4 MiB/s       | **Winner**        |
|                                            | zune-image                              | 49.58 ms    | 24.51 MiB/s       | 4.22× slower      |
| **resize-linear-kernel**                   | fir                                     | 25.67 ms    | 47.34 MiB/s       | 2.75× slower      |
|                                            | image-rs                                | 465.8 ms    | 2.61 MiB/s        | 49.96× slower     |
|                                            | vips                                    | 9.32 ms     | 130.3 MiB/s       | **Winner**        |
|                                            | zune-image                              | 38.79 ms    | 31.33 MiB/s       | 4.16× slower      |
| **rotate 180**                             | libvips                                 | 8.30 ms     | 146.4 MiB/s       | 1.65× slower      |
|                                            | zune-image                              | 5.04 ms     | 241.1 MiB/s       | **Winner**        |
| **rotate 90**                              | image-rs                                | 145.9 ms    | 8.33 MiB/s        | 9.85× slower      |
|                                            | vips                                    | 14.80 ms    | 82.10 MiB/s       | **Winner**        |
|                                            | zune-image                              | 21.10 ms    | 57.58 MiB/s       | 1.43× slower      |
| **sobel**                                  | libvips                                 | 27.45 ms    | 44.28 MiB/s       | 1.76× slower      |
|                                            | zune-image                              | 15.62 ms    | 77.77 MiB/s       | **Winner**        |
| **transpose**                              | zune-image                              | 8.75 ms     | 138.9 MiB/s       | **Winner**        |

## Inflate

| Benchmark                                | Library       | Darwin Time | Darwin Throughput | Darwin Comparison |
|:-----------------------------------------|:--------------|:------------|:------------------|:------------------|
| **enwiki zlib decoding**                 | fdeflate      | 64.46 ms    | 206.6 MiB/s       | 1.68× slower      |
|                                          | flate/zlib-ng | 120.6 ms    | 110.4 MiB/s       | 3.14× slower      |
|                                          | libdeflate    | 38.46 ms    | 346.3 MiB/s       | **Winner**        |
|                                          | zune-inflate  | 66.08 ms    | 201.5 MiB/s       | 1.72× slower      |
| **gzip decoding, image-rs rustdoc json** | flate/zlib-ng | 3.97 ms     | 101.0 MiB/s       | 2.71× slower      |
|                                          | libdeflate    | 1.46 ms     | 274.2 MiB/s       | **Winner**        |
|                                          | zune-inflate  | 3.85 ms     | 104.1 MiB/s       | 2.63× slower      |
| **gzip decoding, tokio-rs source code**  | flate/zlib-ng | 35.63 ms    | 356.8 MiB/s       | 1.64× slower      |
|                                          | libdeflate    | 21.66 ms    | 586.8 MiB/s       | **Winner**        |
|                                          | zune-inflate  | 36.04 ms    | 352.7 MiB/s       | 1.66× slower      |
| **zlib decoding-png zlib**               | fdeflate      | 56.93 ms    | 207.2 MiB/s       | 1.58× slower      |
|                                          | flate/zlib-ng | 101.3 ms    | 116.4 MiB/s       | 2.82× slower      |
|                                          | libdeflate    | 35.94 ms    | 328.2 MiB/s       | **Winner**        |
|                                          | zune-inflate  | 55.81 ms    | 211.4 MiB/s       | 1.55× slower      |

## Jpeg

| Benchmark                               | Library                      | Darwin Time | Darwin Throughput | Darwin Comparison |
|:----------------------------------------|:-----------------------------|:------------|:------------------|:------------------|
| **converted scanline output**           | 64-row caller storage        | 31.12 ms    | 31.40 MiB/s       | 1.019× slower     |
|                                         | full decode output           | 30.53 ms    | 32.01 MiB/s       | **Winner**        |
|                                         | one-row caller storage       | 32.67 ms    | 29.91 MiB/s       | 1.070× slower     |
| **DRI / Restart markers**               | incremental resume           | 2.27 ms     | 60.09 MiB/s       | 1.004× slower     |
|                                         | one-shot                     | 2.26 ms     | 60.34 MiB/s       | **Winner**        |
| **Grayscale decoding**                  | mozjpeg                      | 28.31 ms    | 42.93 MiB/s       | 1.022× slower     |
|                                         | zune-jpeg                    | 27.71 ms    | 43.86 MiB/s       | **Winner**        |
| **Horizontal Sub Sampling**             | mozjpeg                      | 41.24 ms    | 25.98 MiB/s       | 1.27× slower      |
|                                         | zune-jpeg                    | 32.48 ms    | 32.99 MiB/s       | **Winner**        |
| **HV sampling**                         | mozjpeg                      | 36.38 ms    | 26.86 MiB/s       | 1.20× slower      |
|                                         | zune-jpeg                    | 30.21 ms    | 32.35 MiB/s       | **Winner**        |
| **Incremental mode checkpoints**        | first retry incremental-mode | 30.19 ms    | 32.37 MiB/s       | 1.002× slower     |
|                                         | first retry strict-mode      | 53.12 ms    | 18.40 MiB/s       | 1.76× slower      |
|                                         | one-shot default             | 30.24 ms    | 32.32 MiB/s       | 1.004× slower     |
|                                         | one-shot incremental-mode    | 30.12 ms    | 32.45 MiB/s       | **Winner**        |
| **No sampling Baseline decode**         | mozjpeg                      | 50.45 ms    | 24.09 MiB/s       | 1.45× slower      |
|                                         | zune-jpeg                    | 34.80 ms    | 34.92 MiB/s       | **Winner**        |
| **No sampling Progressive decoding**    | mozjpeg                      | 121.0 ms    | 10.94 MiB/s       | 1.13× slower      |
|                                         | zune-jpeg                    | 107.5 ms    | 12.31 MiB/s       | **Winner**        |
| **Progressive Horizontal Sub Sampling** | mozjpeg                      | 99.70 ms    | 11.60 MiB/s       | **Winner**        |
|                                         | zune-jpeg                    | 101.3 ms    | 11.42 MiB/s       | 1.016× slower     |
| **Progressive HV sampling**             | mozjpeg                      | 97.16 ms    | 11.80 MiB/s       | 1.094× slower     |
|                                         | zune-jpeg                    | 88.79 ms    | 12.91 MiB/s       | **Winner**        |
| **Progressive Vertical sub sampling**   | mozjpeg                      | 94.31 ms    | 12.15 MiB/s       | 1.068× slower     |
|                                         | zune-jpeg                    | 88.30 ms    | 12.98 MiB/s       | **Winner**        |
| **raw iMCU-row output**                 | baseline                     | 25.22 ms    | —                 | **Winner**        |
|                                         | progressive                  | 106.1 ms    | —                 | 4.21× slower      |
| **Vertical sub sampling**               | mozjpeg                      | 40.99 ms    | 26.01 MiB/s       | 1.30× slower      |
|                                         | zune-jpeg                    | 31.43 ms    | 33.92 MiB/s       | **Winner**        |
| **zune-jpeg Intrinsics**                | intrinsics                   | 34.56 ms    | 35.16 MiB/s       | **Winner**        |
|                                         | no intrinsics                | 57.57 ms    | 21.11 MiB/s       | 1.67× slower      |

## Png

| Benchmark                        | Library      | Darwin Time | Darwin Throughput | Darwin Comparison |
|:---------------------------------|:-------------|:------------|:------------------|:------------------|
| **PNG decoding  16 bpp**         | image-rs/png | 166.2 ms    | 46.21 MiB/s       | **Winner**        |
|                                  | zune-png     | 193.1 ms    | 39.79 MiB/s       | 1.16× slower      |
| **PNG decoding baseline**        | image-rs/png | 149.3 ms    | 40.14 MiB/s       | 1.13× slower      |
|                                  | zune-png     | 131.9 ms    | 45.43 MiB/s       | **Winner**        |
| **PNG decoding interlaced 8bpp** | image-rs/png | 231.8 ms    | 43.51 MiB/s       | 1.66× slower      |
|                                  | zune-png     | 139.4 ms    | 72.34 MiB/s       | **Winner**        |
| **PNG decoding palette image**   | image-rs/png | 29.49 ms    | 176.7 MiB/s       | **Winner**        |
|                                  | zune-png     | 35.30 ms    | 147.7 MiB/s       | 1.20× slower      |

## Qoi

| Benchmark         | Library   | Darwin Time | Darwin Throughput | Darwin Comparison |
|:------------------|:----------|:------------|:------------------|:------------------|
| **Simple decode** | rapid-qoi | 3.83 ms     | 378.9 MiB/s       | **Winner**        |
|                   | zune-qoi  | 6.89 ms     | 210.5 MiB/s       | 1.80× slower      |

