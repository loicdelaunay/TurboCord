# Third-party code and data

`engine.wasm` contains `fxtranslate` 0.5.1, © Greg Tatum, a rewrite of the engine of Firefox
Translations, under the Mozilla Public License 2.0 (<https://www.mozilla.org/MPL/2.0/>). It is
unmodified: its source is on <https://crates.io/crates/fxtranslate/0.5.1> and
<https://github.com/gregtatum/translations>. `engine/build.sh` builds the module from it.

`packs.tsv` lists the models of Firefox Translations, © Mozilla, under the same licence
(<https://github.com/mozilla/translations>). They are not distributed here: the user downloads
them from Mozilla.

The language of a text is found by `whatlang`, © Sergey Potapov
(<https://github.com/greyblake/whatlang-rs>), and `whichlang`, © 2023 Quickwit Inc.
(<https://github.com/quickwit-oss/whichlang>), both under the following licence.

---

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
