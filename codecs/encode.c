// The two encoders behind one small interface: x264 and SVT-AV1.
#include "fastrec_codecs.h"

#include <EbSvtAv1Enc.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <windows.h>
#include <x264.h>

struct frc_encoder {
    frc_setup s;
    int64_t n;
    // x264
    x264_t *x;
    // SVT-AV1
    EbComponentType *av1;
    EbSvtAv1EncConfiguration config;
    int started, all_sent;
    uint8_t *u, *v; // colours apart, which SVT-AV1 wants
    uint8_t *seen;
    char notes[1024];
};

int32_t frc_version(void) { return FRC_VERSION; }

static FILE *open_file(const char *name, const wchar_t *how) {
    wchar_t wide[1024];
    if (!MultiByteToWideChar(CP_UTF8, 0, name, -1, wide, 1024)) return NULL;
    return _wfopen(wide, how);
}

static void quiet(void *who, int level, const char *text, va_list args) {
    (void)who, (void)level, (void)text, (void)args;
}

static void silent(void *who, SvtAv1LogLevel level, const char *tag, const char *text, va_list args) {
    (void)who, (void)level, (void)tag, (void)text, (void)args;
}

static int open_h264(frc_encoder *e) {
    const frc_setup *s = &e->s;
    x264_param_t p;
    int effort = s->effort < 0 ? 0 : s->effort > 9 ? 9 : s->effort;
    if (x264_param_default_preset(&p, x264_preset_names[effort], NULL)) return -1;
    p.pf_log = quiet;
    p.i_csp = X264_CSP_NV12;
    p.i_width = s->width;
    p.i_height = s->height;
    p.i_fps_num = s->fps_num;
    p.i_fps_den = s->fps_den;
    p.i_timebase_num = s->fps_den;
    p.i_timebase_den = s->fps_num;
    p.b_vfr_input = 0;
    p.i_keyint_max = s->key_frames;
    p.b_annexb = 1;
    p.b_repeat_headers = 0;
    p.i_threads = s->cores > 0 ? s->cores * 3 / 2 : X264_THREADS_AUTO;
    p.vui.i_colorprim = p.vui.i_transfer = p.vui.i_colmatrix = 1; // BT.709
    p.vui.b_fullrange = 0;
    if (s->kbps > 0) {
        p.rc.i_rc_method = X264_RC_ABR;
        p.rc.i_bitrate = s->kbps;
    } else {
        p.rc.i_rc_method = X264_RC_CRF;
        p.rc.f_rf_constant = (float)s->quality / 10.0f;
    }
    if (s->pass) {
        p.rc.b_stat_write = s->pass == 1;
        p.rc.b_stat_read = s->pass == 2;
        p.rc.psz_stat_out = p.rc.psz_stat_in = e->notes;
        if (s->pass == 1) x264_param_apply_fastfirstpass(&p);
    }
    if (x264_param_apply_profile(&p, "high")) return -1;
    e->x = x264_encoder_open(&p);
    return e->x ? 0 : -1;
}

static int read_notes(frc_encoder *e) {
    FILE *f = open_file(e->notes, L"rb");
    if (!f) return -1;
    fseek(f, 0, SEEK_END);
    long size = ftell(f);
    rewind(f);
    int ok = size > 0 && (e->seen = malloc((size_t)size)) && fread(e->seen, 1, (size_t)size, f) == (size_t)size;
    fclose(f);
    e->config.rc_stats_buffer.buf = e->seen;
    e->config.rc_stats_buffer.sz = (uint64_t)size;
    return ok ? 0 : -1;
}

static int open_av1(frc_encoder *e) {
    const frc_setup *s = &e->s;
    svt_av1_set_log_callback(silent, NULL);
    if (svt_av1_enc_init_handle(&e->av1, &e->config) != EB_ErrorNone) return -1;
    EbSvtAv1EncConfiguration *c = &e->config;
    c->source_width = (uint32_t)s->width;
    c->source_height = (uint32_t)s->height;
    c->frame_rate_numerator = (uint32_t)s->fps_num;
    c->frame_rate_denominator = (uint32_t)s->fps_den;
    c->encoder_bit_depth = 8;
    c->encoder_color_format = EB_YUV420;
    c->enc_mode = (int8_t)s->effort;
    c->intra_period_length = s->key_frames - 1;
    c->color_primaries = EB_CICP_CP_BT_709;
    c->transfer_characteristics = EB_CICP_TC_BT_709;
    c->matrix_coefficients = EB_CICP_MC_BT_709;
    c->color_range = EB_CR_STUDIO_RANGE;
    if (s->kbps > 0) {
        c->rate_control_mode = SVT_AV1_RC_MODE_VBR;
        c->target_bit_rate = (uint32_t)s->kbps * 1000;
    } else {
        c->rate_control_mode = SVT_AV1_RC_MODE_CQP_OR_CRF;
        c->qp = (uint32_t)(s->quality / 10);
    }
    if (s->cores > 0) {
        char cores[12];
        snprintf(cores, sizeof cores, "%d", s->cores >= 12 ? 6 : s->cores >= 8 ? 5 : s->cores >= 4 ? 4 : s->cores);
        svt_av1_enc_parse_parameter(c, "lp", cores);
    }
    c->pass = s->pass;
    if (s->pass == 2 && read_notes(e)) return -1;
    if (svt_av1_enc_set_parameter(e->av1, c) != EB_ErrorNone) return -1;
    if (svt_av1_enc_init(e->av1) != EB_ErrorNone) return -1;
    e->started = 1;
    size_t part = (size_t)(s->width / 2) * (size_t)(s->height / 2);
    e->u = malloc(part);
    e->v = malloc(part);
    return e->u && e->v ? 0 : -1;
}

int32_t frc_open(const frc_setup *s, frc_encoder **to) {
    *to = NULL;
    if (s->width < 64 || s->height < 64 || (s->width | s->height) & 1 || s->fps_num <= 0 || s->fps_den <= 0) return -2;
    frc_encoder *e = calloc(1, sizeof *e);
    if (!e) return -1;
    e->s = *s;
    if (s->pass) {
        if (!s->notes || strlen(s->notes) >= sizeof e->notes) {
            free(e);
            return -2;
        }
        strcpy(e->notes, s->notes);
    }
    e->s.notes = NULL;
    int bad = s->codec == FRC_AV1 ? open_av1(e) : open_h264(e);
    if (bad) {
        frc_close(e);
        return -1;
    }
    *to = e;
    return 0;
}

// What SVT-AV1 has ready. Waits for everything once all pictures are there.
static int take_av1(frc_encoder *e, frc_out out, void *to) {
    for (;;) {
        EbBufferHeaderType *p = NULL;
        EbErrorType got = svt_av1_enc_get_packet(e->av1, &p, (uint8_t)e->all_sent);
        if (got == EB_NoErrorEmptyQueue) return 0;
        if (got != EB_ErrorNone || !p) return -1;
        int last = (p->flags & EB_BUFFERFLAG_EOS) != 0, bad = (p->flags & EB_BUFFERFLAG_ERROR_MASK) != 0;
        if (!bad && p->n_filled_len > 0 && e->s.pass != 1)
            out(to, p->p_buffer, p->n_filled_len, p->pts, p->pic_type == EB_AV1_KEY_PICTURE);
        svt_av1_enc_release_out_buffer(&p);
        if (bad) return -1;
        if (last) return 0;
    }
}

int32_t frc_header(frc_encoder *e, frc_out out, void *to) {
    if (e->s.codec == FRC_AV1) {
        EbBufferHeaderType *h = NULL;
        if (svt_av1_enc_stream_header(e->av1, &h) != EB_ErrorNone || !h) return -1;
        out(to, h->p_buffer, h->n_filled_len, -1, 0);
        svt_av1_enc_stream_header_release(h);
        return 0;
    }
    x264_nal_t *nal;
    int count, size = x264_encoder_headers(e->x, &nal, &count);
    if (size <= 0 || count < 2) return -1;
    // SPS and PPS; what follows only names the encoder.
    out(to, nal[0].p_payload, (size_t)(nal[0].i_payload + nal[1].i_payload), -1, 0);
    return 0;
}

static int give_h264(frc_encoder *e, x264_picture_t *in, frc_out out, void *to) {
    x264_nal_t *nal;
    x264_picture_t done;
    int count, size = x264_encoder_encode(e->x, &nal, &count, in, &done);
    if (size < 0) return -1;
    if (size > 0 && e->s.pass != 1) out(to, nal[0].p_payload, (size_t)size, done.i_pts, done.b_keyframe);
    return 0;
}

int32_t frc_frame(frc_encoder *e, const uint8_t *y, const uint8_t *uv, size_t stride, frc_out out, void *to) {
    int64_t n = e->n++;
    if (e->s.codec == FRC_H264) {
        x264_picture_t in;
        x264_picture_init(&in);
        in.img.i_csp = X264_CSP_NV12;
        in.img.i_plane = 2;
        in.img.plane[0] = (uint8_t *)y;
        in.img.plane[1] = (uint8_t *)uv;
        in.img.i_stride[0] = in.img.i_stride[1] = (int)stride;
        in.i_pts = n;
        return give_h264(e, &in, out, to);
    }
    size_t w = (size_t)e->s.width / 2, h = (size_t)e->s.height / 2;
    for (size_t row = 0; row < h; row++) {
        const uint8_t *from = uv + row * stride;
        uint8_t *u = e->u + row * w, *v = e->v + row * w;
        for (size_t i = 0; i < w; i++) u[i] = from[2 * i], v[i] = from[2 * i + 1];
    }
    EbSvtIOFormat planes = {
        .luma = (uint8_t *)y, .cb = e->u, .cr = e->v,
        .y_stride = (uint32_t)stride, .cb_stride = (uint32_t)w, .cr_stride = (uint32_t)w,
    };
    EbBufferHeaderType in = {0};
    in.size = sizeof in;
    in.p_buffer = (uint8_t *)&planes;
    in.n_filled_len = (uint32_t)(w * h * 6);
    in.pts = n;
    in.pic_type = EB_AV1_INVALID_PICTURE;
    if (svt_av1_enc_send_picture(e->av1, &in) != EB_ErrorNone) return -1;
    return take_av1(e, out, to);
}

int32_t frc_finish(frc_encoder *e, frc_out out, void *to) {
    if (e->s.codec == FRC_H264) {
        while (x264_encoder_delayed_frames(e->x) > 0)
            if (give_h264(e, NULL, out, to)) return -1;
        return 0;
    }
    EbBufferHeaderType end = {0};
    end.size = sizeof end;
    end.flags = EB_BUFFERFLAG_EOS;
    end.pic_type = EB_AV1_INVALID_PICTURE;
    if (svt_av1_enc_send_picture(e->av1, &end) != EB_ErrorNone) return -1;
    e->all_sent = 1;
    if (take_av1(e, out, to)) return -1;
    if (e->s.pass != 1) return 0;
    SvtAv1FixedBuf seen = {0};
    if (svt_av1_enc_get_stream_info(e->av1, SVT_AV1_STREAM_INFO_FIRST_PASS_STATS_OUT, &seen) != EB_ErrorNone) return -1;
    FILE *f = open_file(e->notes, L"wb");
    if (!f) return -1;
    size_t written = fwrite(seen.buf, 1, seen.sz, f);
    return fclose(f) == 0 && written == seen.sz ? 0 : -1;
}

// Also in the middle of the work.
void frc_close(frc_encoder *e) {
    if (!e) return;
    if (e->x) x264_encoder_close(e->x);
    if (e->av1) {
        if (e->started && !e->all_sent) {
            // It only stops once it has worked through what it was given.
            EbBufferHeaderType end = {0};
            end.size = sizeof end;
            end.flags = EB_BUFFERFLAG_EOS;
            end.pic_type = EB_AV1_INVALID_PICTURE;
            if (svt_av1_enc_send_picture(e->av1, &end) == EB_ErrorNone) {
                e->all_sent = 1;
                for (;;) {
                    EbBufferHeaderType *p = NULL;
                    if (svt_av1_enc_get_packet(e->av1, &p, 1) != EB_ErrorNone || !p) break;
                    int last = (p->flags & (EB_BUFFERFLAG_EOS | EB_BUFFERFLAG_ERROR_MASK)) != 0;
                    svt_av1_enc_release_out_buffer(&p);
                    if (last) break;
                }
            }
        }
        if (e->started) svt_av1_enc_deinit(e->av1);
        svt_av1_enc_deinit_handle(e->av1);
    }
    free(e->u);
    free(e->v);
    free(e->seen);
    free(e);
}
