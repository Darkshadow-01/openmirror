#ifndef AVCODEC_AVFFT_H
#define AVCODEC_AVFFT_H

#include <stdint.h>

typedef struct AVFFTComplex {
    double re, im;
} AVFFTComplex;

typedef struct AVFFTContext AVFFTContext;

AVFFTContext *av_fft_init(int nbits, int inverse);
void av_fft_permute(AVFFTContext *s, AVFFTComplex *z);
void av_fft_calc(AVFFTContext *s, AVFFTComplex *z);
void av_fft_end(AVFFTContext *s);

#endif /* AVCODEC_AVFFT_H */
