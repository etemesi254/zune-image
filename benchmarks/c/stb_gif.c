/*
 * GIF decoding with stb_image (v2.34, vendored as c/stb_image.h), the C
 * baseline for the GIF benchmarks.
 */
#define STB_IMAGE_IMPLEMENTATION
#define STBI_ONLY_GIF
#define STBI_NO_STDIO
#include "stb_image.h"

#include <stdlib.h>

/* Decode every frame with the public API, which returns them all composited
 * in one buffer. Returns the number of frames, 0 on error. */
int zune_bench_stb_gif_all_frames(const unsigned char *data, int len, int *width, int *height)
{
    int z = 0, comp = 0;
    int *delays = NULL;
    unsigned char *out = stbi_load_gif_from_memory(data, len, &delays, width, height, &z, &comp, 4);
    if (!out)
        return 0;
    stbi_image_free(out);
    stbi_image_free(delays);
    return z;
}

/* Decode every frame one at a time onto stb's own canvas, as a streaming
 * caller would, without collecting them. Returns the number of frames. */
int zune_bench_stb_gif_frame_loop(const unsigned char *data, int len)
{
    stbi__context s;
    stbi__gif *g;
    int comp, frames = 0;
    stbi__start_mem(&s, data, len);
    g = (stbi__gif *)calloc(1, sizeof(stbi__gif));
    if (!g)
        return 0;
    for (;;) {
        /* passing no saved canvas is equivalent unless a frame restores
         * the previous one */
        unsigned char *pixels = stbi__gif_load_next(&s, g, &comp, 4, NULL);
        if (!pixels || pixels == (unsigned char *)&s)
            break;
        frames++;
    }
    free(g->out);
    free(g);
    return frames;
}
