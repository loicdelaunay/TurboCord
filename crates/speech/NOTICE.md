# Third-party code and data

The recogniser is `tinyasr` (<https://github.com/dkaraush/tinyasr>), under the Apache License 2.0, copied in
`vendor/tinyasr`.

`packs.tsv` lists its models, under the same licence. They are not distributed here: the application downloads
those it needs from that repository. Most were trained on YODAS v3 (ESPnet, CC BY 3.0). `silero_vad.onnx` is Silero
VAD (<https://github.com/snakers4/silero-vad>), under the MIT licence.
