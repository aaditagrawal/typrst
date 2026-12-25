# Angles and real calculations

> This page describes the small renderer, `--engine native`. The default engine
> compiles these documents like Typst 0.15.1 does. Where the page says that a
> document is delegated to Typst, the small renderer refuses it.

Angles use `deg` or `rad`. Convert with `.deg()` and `.rad()`. Typst
displays angles in degrees rounded to two decimal places. As with lengths,
adding an angle requires another angle. Multiply an angle by a number or
a percentage, or divide it by a number or another angle.

```typst
#let a = 90deg * 50%
#calc.sin(a)
#calc.atan2(-2, -3).deg()
#calc.norm(p: 3, 1, 2)
```

`calc.sin`, `cos`, and `tan` accept angles or unitless values in radians.
Their inverses `asin`, `acos`, `atan`, and `atan2` return angles. Typst takes
the x coordinate first in `atan2(x, y)`. Also available are `sinh`, `cosh`,
`tanh`, `asinh`, `acosh`, `atanh`, `erf`, `exp`, `ln`, `log`, `pow`,
`root`, and `norm`. The default logarithm base is 10. The default norm
uses `p: 2`.

## Native limits

- Invalid domains and arguments delegate to Typst for a source diagnostic.
  For example, `calc.root(-8, 3)` is real, but `calc.root(-8, 2)` delegates.
- Trigonometric inputs must be under about 1.64 million radians in
  magnitude. A finite large tangent near a quarter turn can be displayed,
  even when later arithmetic on that result exceeds the usual 10¹² limit.
- The exponential input range is −700 through 28. `sinh` and `cosh`
  accept magnitudes up to 28. The result must still fit the native range.
- Base-two `calc.pow` with real operands handles integer and half-integer
  exponents. Other real powers require bounded exponents and normal
  nonzero bases, with a separate case for zero raised to a positive power.
  A norm can also delegate if an intermediate power exceeds these limits.

## Precision and source

One bit can change the last digit of a printed number. The Blood files
`language_trig.blood`, `language_exponential.blood` and `language_power.blood`
adapt finite-input portions of the elementary functions in
[rust-lang/libm 0.2.11](https://crates.io/crates/libm/0.2.11), the version
pinned by Typst 0.15.1. The native compiler does not link that crate.
The regression test compares printed results directly with Typst.

```sh
python3 -m unittest scripts.test_language.LanguageTests.test_real_calculations_and_angle_units
```

## License notices

The MIT license applies to rust-lang/libm.

```text
Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

The following notices accompany the routines derived from FreeBSD msun.

```text
Copyright (C) 1993 by Sun Microsystems, Inc. All rights reserved.

Developed at SunSoft, a Sun Microsystems, Inc. business.
Permission to use, copy, modify, and distribute this
software is freely granted, provided that this notice
is preserved.

Copyright (C) 1993 by Sun Microsystems, Inc. All rights reserved.

Developed at SunPro, a Sun Microsystems, Inc. business.
Permission to use, copy, modify, and distribute this
software is freely granted, provided that this notice
is preserved.

Copyright (C) 2004 by Sun Microsystems, Inc. All rights reserved.

Permission to use, copy, modify, and distribute this
software is freely granted, provided that this notice
is preserved.

Copyright 2004 Sun Microsystems, Inc.  All Rights Reserved.

Permission to use, copy, modify, and distribute this
software is freely granted, provided that this notice
is preserved.
```
