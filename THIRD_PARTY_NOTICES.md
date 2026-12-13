# Third-party notices

## Steam Controller illustration

`assets/steam_controller.svg` is adapted from the Steam Controller illustration in
[lgl-noctalia-widgets](https://github.com/linuxgamerlife/lgl-noctalia-widgets)
(`apps/lgl-steam-controller/steam-controller/assets/controller.svg`), including
its input-overlay geometry knowledge. Gyro4U modifies the layout, View/Menu
placement, trackpad geometry, and stroke weights for its own canvas.

Copyright (c) 2026 Jarek

MIT License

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

## GameSir Tarantula Pro onboard protocol

The onboard configuration protocol facts and GameSir key/mapping tables in
`src/gamesir_config.rs` and `src/gamesir.rs` were derived from
[GameGent](https://github.com/HttpKiwi/GameGent), which documents the Tarantula Pro
configuration protocol reverse engineered from GameSir Connect.

GameGent is licensed under the GNU General Public License v3.0. Gyro4U contains an
independent implementation written from the documented protocol facts; no GameGent
source code is copied.
