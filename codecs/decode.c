// dav1d behind a small interface: AV1 in, NV12 out.
#include "fastrec_codecs.h"

#include <dav1d/dav1d.h>
#include <errno.h>
#include <stdlib.h>
#include <string.h>

struct frc_decoder {
    Dav1dContext *c;
    Dav1dData data;
    Dav1dPicture next;
    int there;
    int asked; // since the last data
};

int32_t frc_decoder_open(int32_t cores, frc_decoder **to) {
    *to = NULL;
    frc_decoder *d = calloc(1, sizeof *d);
    if (!d) return -1;
    Dav1dSettings s;
    dav1d_default_settings(&s);
    s.n_threads = cores > 0 ? cores : 0;
    s.logger.callback = NULL;
    if (dav1d_open(&d->c, &s) < 0) {
        free(d);
        return -1;
    }
    *to = d;
    return 0;
}

static int push(frc_decoder *d) {
    if (d->data.sz == 0) return 0;
    int got = dav1d_send_data(d->c, &d->data);
    if (got == DAV1D_ERR(EAGAIN)) return 0;
    if (got < 0) dav1d_data_unref(&d->data);
    else d->asked = 0;
    return got;
}

int32_t frc_give(frc_decoder *d, const uint8_t *data, size_t size, int64_t time) {
    if (d->data.sz > 0) return 1; // take the pictures first
    uint8_t *room = dav1d_data_create(&d->data, size);
    if (!room) return -1;
    memcpy(room, data, size);
    d->data.m.timestamp = time;
    return push(d) < 0 ? -1 : 0;
}

// dav1d works on several pictures at once. Whoever asks twice without new data
// in between waits for all of them, so that happens only with `all`.
int32_t frc_look(frc_decoder *d, int32_t all, frc_picture *next) {
    while (!d->there) {
        if (d->data.sz == 0 && d->asked > (all ? 1 : 0)) return 1;
        int got = dav1d_get_picture(d->c, &d->next);
        d->asked++;
        if (got == 0) {
            d->there = 1;
            if (all) d->asked = 1;
        } else if (got != DAV1D_ERR(EAGAIN) || (d->data.sz > 0 && push(d) < 0)) {
            return -1;
        }
    }
    const Dav1dPicture *p = &d->next;
    if (p->p.layout != DAV1D_PIXEL_LAYOUT_I420 && p->p.layout != DAV1D_PIXEL_LAYOUT_I400) {
        dav1d_picture_unref(&d->next);
        d->there = 0;
        return -1;
    }
    next->width = p->p.w;
    next->height = p->p.h;
    next->time = p->m.timestamp;
    next->bt601 = p->seq_hdr->mtrx == DAV1D_MC_BT601 || p->seq_hdr->mtrx == DAV1D_MC_BT470BG;
    next->full_range = p->seq_hdr->color_range;
    return 0;
}

// Pictures with more than 8 bits lose the lowest ones.
static inline uint8_t at(const uint8_t *row, int i, int wide, int shift) {
    return wide ? (uint8_t)(((const uint16_t *)row)[i] >> shift) : row[i];
}

int32_t frc_take(frc_decoder *d, uint8_t *y, uint8_t *uv, size_t stride) {
    if (!d->there) return 1;
    Dav1dPicture *p = &d->next;
    int w = p->p.w, h = p->p.h, wide = p->p.bpc > 8, shift = p->p.bpc - 8;
    for (int row = 0; row < h; row++) {
        const uint8_t *from = (const uint8_t *)p->data[0] + row * p->stride[0];
        uint8_t *to = y + (size_t)row * stride;
        if (!wide) memcpy(to, from, (size_t)w);
        else for (int i = 0; i < w; i++) to[i] = at(from, i, 1, shift);
    }
    int cw = (w + 1) / 2, ch = (h + 1) / 2, grey = p->p.layout == DAV1D_PIXEL_LAYOUT_I400;
    for (int row = 0; row < ch; row++) {
        uint8_t *to = uv + (size_t)row * stride;
        if (grey) {
            memset(to, 128, (size_t)cw * 2);
            continue;
        }
        const uint8_t *u = (const uint8_t *)p->data[1] + row * p->stride[1];
        const uint8_t *v = (const uint8_t *)p->data[2] + row * p->stride[1];
        if (!wide) for (int i = 0; i < cw; i++) to[2 * i] = u[i], to[2 * i + 1] = v[i];
        else for (int i = 0; i < cw; i++) to[2 * i] = at(u, i, 1, shift), to[2 * i + 1] = at(v, i, 1, shift);
    }
    dav1d_picture_unref(&d->next);
    d->there = 0;
    return 0;
}

void frc_flush(frc_decoder *d) {
    if (d->there) dav1d_picture_unref(&d->next);
    if (d->data.sz > 0) dav1d_data_unref(&d->data);
    d->there = d->asked = 0;
    dav1d_flush(d->c);
}

void frc_decoder_close(frc_decoder *d) {
    if (!d) return;
    frc_flush(d);
    dav1d_close(&d->c);
    free(d);
}
