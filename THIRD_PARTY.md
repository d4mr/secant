# Third-party work

Secant is MIT (see `LICENSE`). Some of its source and data comes from other
projects, under the licences below. Secant's Cargo dependencies are fetched
by Cargo and keep their own licences; an app that ships a binary should
collect their notices (for example with `cargo about`).

## GPUI and gpui_wgpu

Copyright 2022 - 2025 Zed Industries, Inc. Apache License 2.0; the full text
is in `LICENSES/GPUI-Apache-2.0.txt`.

Adapted for Secant's renderer, and changed to fit it:

- `src/gpu_shaders.rs`: the `Interpolation::Gpui` gradient functions and the
  `Falloff::Gpui` drop shadow, from `gpui_wgpu/src/shaders.wgsl`.
- `src/theme.rs`: `hsl_to_rgb`, from `gpui/src/color.rs`.
- `tests/paint.rs`: the same functions on the CPU, to check the shader.

## Ghostty

Copyright (c) 2024 Mitchell Hashimoto, Ghostty contributors. MIT (text
below).

- `editor/src/terminal/sprite.rs` adapts the shapes of Ghostty's sprite font
  (`src/font/sprite/draw`).
- The `term` feature links libghostty-vt. It is not in this repository:
  `editor/term/fetch-libghostty.sh` fetches and builds the commit in
  `editor/term/GHOSTTY_COMMIT`. The library contains simdutf (Apache-2.0 or
  MIT), Google Highway (Apache-2.0 or BSD-3-Clause), Wuffs (Apache-2.0 or
  MIT), uucode (MIT) and Zig's compiler-rt (MIT, and Apache-2.0 with the
  LLVM exception). An app that ships it carries their notices too.

## Phosphor Icons

Copyright (c) 2023 Phosphor Icons. MIT (text below).

- `kit/src/chrome/phosphor.txt` is the fill set of `phosphor-icons/core` at
  2b75f3ad, converted to one line per icon. The company logos in it belong to
  their owners.
- `kit/src/chrome/drawn.txt` is drawn after its icons.
- A few glyphs in `kit/src/chrome/glyphs.rs` are drawn after its icons, as
  noted beside each.

## Tabler Icons

Copyright (c) 2020-2026 Paweł Kuna. MIT (text below).

- A few glyphs in `kit/src/chrome/glyphs.rs` are drawn after its icons, as
  noted beside each.

## Lucide

ISC License

Copyright (c) for portions of Lucide are held by Cole Bemis 2013-2022 as part
of Feather (MIT, text below). All other copyright (c) for Lucide are held by
Lucide Contributors 2022.

- `kit/src/chrome/glyphs.rs`: the paths noted there as Lucide's.
- `editor/src/markdown/view.rs`, `tests/vector.rs` and a comment in
  `src/el.rs`: the check mark.

Permission to use, copy, modify, and/or distribute this software for any
purpose with or without fee is hereby granted, provided that the above
copyright notice and this permission notice appear in all copies.

THE SOFTWARE IS PROVIDED "AS IS" AND THE AUTHOR DISCLAIMS ALL WARRANTIES WITH
REGARD TO THIS SOFTWARE INCLUDING ALL IMPLIED WARRANTIES OF MERCHANTABILITY
AND FITNESS. IN NO EVENT SHALL THE AUTHOR BE LIABLE FOR ANY SPECIAL, DIRECT,
INDIRECT, OR CONSEQUENTIAL DAMAGES OR ANY DAMAGES WHATSOEVER RESULTING FROM
LOSS OF USE, DATA OR PROFITS, WHETHER IN AN ACTION OF CONTRACT, NEGLIGENCE OR
OTHER TORTIOUS ACTION, ARISING OUT OF OR IN CONNECTION WITH THE USE OR
PERFORMANCE OF THIS SOFTWARE.

## Flutter

Copyright 2014 The Flutter Authors. All rights reserved. BSD-3-Clause (text
below).

- `src/touch.rs`: the curve in `carried`, from
  `BouncingScrollPhysics.carriedMomentum`.

Redistribution and use in source and binary forms, with or without
modification, are permitted provided that the following conditions are met:

- Redistributions of source code must retain the above copyright notice, this
  list of conditions and the following disclaimer.
- Redistributions in binary form must reproduce the above copyright notice,
  this list of conditions and the following disclaimer in the documentation
  and/or other materials provided with the distribution.
- Neither the name of Google Inc. nor the names of its contributors may be
  used to endorse or promote products derived from this software without
  specific prior written permission.

THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS "AS IS" AND
ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE IMPLIED
WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR PURPOSE ARE
DISCLAIMED. IN NO EVENT SHALL THE COPYRIGHT OWNER OR CONTRIBUTORS BE LIABLE FOR
ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL, EXEMPLARY, OR CONSEQUENTIAL DAMAGES
(INCLUDING, BUT NOT LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES;
LOSS OF USE, DATA, OR PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON
ANY THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT
(INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE OF THIS
SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.

## Constants and test data

- `src/color.rs` uses the Oklab matrices published by Björn Ottosson, and an
  approximation of APCA lightness contrast.
- `editor/tests/fixtures/starship_prompt.bin` is terminal output of the
  Starship prompt (ISC, Copyright (c) 2019-2022, Starship Contributors) with
  its Gruvbox preset.

## The MIT License

For Ghostty, Phosphor Icons, Tabler Icons and Feather, with the copyright
lines above:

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
