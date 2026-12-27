// The sine and the cosine of one angle. Where a program needs both, LLVM joins the two calls into the system's function
// for that, whose last bits can differ from those of the separate functions.
#ifndef __APPLE__
#define _GNU_SOURCE
#endif
#include <math.h>

typedef struct { double sin, cos; } typrst_pair;
typedef struct { float sin, cos; } typrst_pairf;

typrst_pair typrst_c_sincos(double x) {
    typrst_pair p;
#ifdef __APPLE__
    __sincos(x, &p.sin, &p.cos);
#else
    sincos(x, &p.sin, &p.cos);
#endif
    return p;
}

typrst_pairf typrst_c_sincosf(float x) {
    typrst_pairf p;
#ifdef __APPLE__
    __sincosf(x, &p.sin, &p.cos);
#else
    sincosf(x, &p.sin, &p.cos);
#endif
    return p;
}
