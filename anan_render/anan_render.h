#pragma once
#include <stddef.h>
#include <stdint.h>

typedef struct AnanRenderer AnanRenderer;
typedef struct { uint8_t *data; size_t len; } AnanBuffer;

enum { ANAN_OK = 0, ANAN_INVALID_ARGUMENT = 1, ANAN_INVALID_UTF8 = 2, ANAN_OPERATION_FAILED = 3, ANAN_PANIC = 4 };
enum { ANAN_LOAD_REALTIME = 0, ANAN_LOAD_PRELOAD = 1 };
enum { ANAN_FORM_NORMAL = 0, ANAN_FORM_SUPER = 1 };
enum { ANAN_SIZE_SMALLER = 0, ANAN_SIZE_ORIGINAL = 1 };

int32_t anan_renderer_create(const uint8_t *assets_dir, size_t assets_dir_len, uint32_t load_mode, AnanRenderer **out_renderer);
int32_t anan_renderer_render_png(const AnanRenderer *renderer, const uint8_t *word, size_t word_len, const uint8_t *emotion, size_t emotion_len, uint32_t form, uint32_t image_size, uint8_t font_size, AnanBuffer *out_png);
void anan_buffer_free(AnanBuffer *buffer);
void anan_renderer_free(AnanRenderer *renderer);
