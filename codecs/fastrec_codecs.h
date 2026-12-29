// What FastRec-Codecs.dll offers: video encoders and a decoder that work on the
// processor. `src/video_out/codecs.rs` is the other side; whoever changes a
// struct or a function here counts FRC_VERSION up in both.
#ifndef FASTREC_CODECS_H
#define FASTREC_CODECS_H
#include <stddef.h>
#include <stdint.h>

#define FRC_VERSION 1
#define FRC_API __declspec(dllexport)

enum { FRC_H264 = 0, FRC_AV1 = 1 };

typedef struct {
    int32_t codec;
    int32_t width, height; // both even
    int32_t fps_num, fps_den;
    int32_t kbps;       // average; 0 = go by `quality`
    int32_t quality;    // like x264's CRF, times 10
    int32_t key_frames; // from one full picture to the next
    int32_t effort;     // x264: 0..9 (ultrafast..placebo), SVT-AV1: its preset
    int32_t cores;      // 0 = all
    int32_t pass;       // 0 = the only one, 1 = look, 2 = with what the first one saw
    const char *notes;  // file for what the first pass saw, UTF-8
} frc_setup;

// One finished frame: its bytes, its number as it was given, and whether a
// player can start there.
typedef void (*frc_out)(void *to, const uint8_t *data, size_t size, int64_t n, int32_t key);

typedef struct frc_encoder frc_encoder;
typedef struct frc_decoder frc_decoder;

typedef struct {
    int32_t width, height;
    int64_t time;
    int32_t bt601, full_range;
} frc_picture;

// All of these give 0 when it worked.
FRC_API int32_t frc_version(void);
FRC_API int32_t frc_open(const frc_setup *s, frc_encoder **e);
// The codec's header, as frame -1.
FRC_API int32_t frc_header(frc_encoder *e, frc_out out, void *to);
// Pictures are numbered from 0 on, in the order they are given.
FRC_API int32_t frc_frame(frc_encoder *e, const uint8_t *y, const uint8_t *uv, size_t stride, frc_out out, void *to);
FRC_API int32_t frc_finish(frc_encoder *e, frc_out out, void *to);
FRC_API void frc_close(frc_encoder *e);

// AV1. `frc_look` gives 1 when it needs more data first. With `all` nothing more
// comes, and it hands out what it still has.
FRC_API int32_t frc_decoder_open(int32_t cores, frc_decoder **d);
FRC_API int32_t frc_give(frc_decoder *d, const uint8_t *data, size_t size, int64_t time);
FRC_API int32_t frc_look(frc_decoder *d, int32_t all, frc_picture *next);
// Copies the picture that `frc_look` told of as NV12 and lets go of it.
FRC_API int32_t frc_take(frc_decoder *d, uint8_t *y, uint8_t *uv, size_t stride);
FRC_API void frc_flush(frc_decoder *d);
FRC_API void frc_decoder_close(frc_decoder *d);
#endif
