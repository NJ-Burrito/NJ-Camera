# Third-party material in the engine crates

## Models and data (in `crates/face/models`)

Google MediaPipe, licensed Apache-2.0 (stated in each model card). Downloaded 2026-12-23 and converted
to ONNX with `convert.py`, which checks the checksums below. The one change: the segmentation model's
custom `Convolution2DTransposeBias` op is rewritten as a standard `ConvTranspose`.

| File here | From | SHA-256 of the download | Licence source |
| --- | --- | --- | --- |
| `face_detector.onnx`, `face_landmarks_detector.onnx` | <https://storage.googleapis.com/mediapipe-models/face_landmarker/face_landmarker/float16/1/face_landmarker.task> | `64184e229b263107bc2b804c6625db1341ff2bb731874b0bcc2fe6544e0bc9ff` | [BlazeFace card](https://storage.googleapis.com/mediapipe-assets/MediaPipe%20BlazeFace%20Model%20Card%20(Short%20Range).pdf), [Face Mesh V2 card](https://storage.googleapis.com/mediapipe-assets/Model%20Card%20MediaPipe%20Face%20Mesh%20V2.pdf) |
| `selfie.onnx` | <https://storage.googleapis.com/mediapipe-models/image_segmenter/selfie_segmenter_landscape/float16/latest/selfie_segmenter_landscape.tflite> | `490e9ea734313e0de10fa0cd9e3c6133e36ea4db2b7a49bde9ef019f72796b8e` | [Selfie Segmentation card](https://storage.googleapis.com/mediapipe-assets/Model%20Card%20MediaPipe%20Selfie%20Segmentation.pdf) |
| `canonical_face_model.obj` (unchanged) | <https://raw.githubusercontent.com/google-ai-edge/mediapipe/master/mediapipe/modules/face_geometry/data/canonical_face_model.obj> | `8bac80443397e113f41a8b565ea72c59390bc031d9defab289dba7bc0c54e618` | [MediaPipe LICENSE](https://github.com/google-ai-edge/mediapipe/blob/master/LICENSE) |

## Art

Everything in `crates/render/art` is original, drawn for this project (MIT).

## Fonts

`assets/fonts`: NJ Sans and NJ Serif Display from NJ-Font 1.0 (<https://github.com/NJ-Burrito/NJ-Font>),
SIL Open Font License 1.1, built from Source Sans 3, Source Serif 4, Noto Sans Arabic and Noto Naskh
Arabic. The licence with all notices is `assets/fonts/OFL.txt`.

## Libraries

Direct: `ort` (MIT or Apache-2.0) with ONNX Runtime (MIT), fetched and checksum-verified by `ort-sys`
at build time; `wgpu` and `pollster` (MIT or Apache-2.0); `resvg`/`usvg` (Apache-2.0 or MIT) with
`tiny-skia` (BSD-3-Clause).

Transitive licences outside MIT/Apache/BSD, all permissive: ISC (`libloading`, `hmac-sha256`),
Zlib (`foldhash`), Unicode-3.0 (`unicode-ident`), CDLA-Permissive-2.0 (`webpki-root-certs`).
List them again with `cargo tree -p open-camera-render -e normal,build --format "{l} {p}"`.

## DirectML.dll: named by the program, never loaded

The models run on the processor. ONNX Runtime's prebuilt library still names Microsoft's
`DirectML.dll` (proprietary), so the program delay-loads it: nothing calls it and it is not
loaded or shipped. ONNX Runtime telemetry is turned off.
