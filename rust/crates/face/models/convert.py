"""Rebuilds the ONNX models in this folder from Google's published MediaPipe files.

Run from an empty folder:
  uv run --no-project --python 3.11 --with tensorflow-cpu==2.15.1 --with tf2onnx==1.16.1 \
      --with onnx==1.15.0 --with "numpy<2" python -I <path>/convert.py <this folder>
Downloads are checked against SHA-256 before anything reads them. All three models are Apache-2.0.
"""
import hashlib, pathlib, subprocess, sys, urllib.request, zipfile

BASE = "https://storage.googleapis.com/mediapipe-models/"
DOWNLOADS = {
    "face_landmarker.task": (
        BASE + "face_landmarker/face_landmarker/float16/1/face_landmarker.task",
        "64184e229b263107bc2b804c6625db1341ff2bb731874b0bcc2fe6544e0bc9ff",
    ),
    "selfie.tflite": (
        BASE + "image_segmenter/selfie_segmenter_landscape/float16/latest/selfie_segmenter_landscape.tflite",
        "490e9ea734313e0de10fa0cd9e3c6133e36ea4db2b7a49bde9ef019f72796b8e",
    ),
}


def fix_transpose_bias(path):
    """MediaPipe's one custom op is a ConvTranspose with bias on an NHWC tensor."""
    import numpy as np, onnx
    from onnx import helper, numpy_helper

    model = onnx.load(path)
    graph = model.graph
    for index, node in enumerate(graph.node):
        if node.op_type != "TFL_Convolution2DTransposeBias":
            continue
        data, weights, bias = node.input
        tensor = next(t for t in graph.initializer if t.name == weights)
        kernel = numpy_helper.to_array(tensor).transpose(3, 0, 1, 2)  # out,h,w,in -> in,out,h,w
        tensor.CopyFrom(numpy_helper.from_array(np.ascontiguousarray(kernel), weights))
        stride = [2, 2]
        new = [
            helper.make_node("Transpose", [data], [data + "_nchw"], perm=[0, 3, 1, 2]),
            helper.make_node("ConvTranspose", [data + "_nchw", weights, bias], [data + "_up"],
                             strides=stride, kernel_shape=list(kernel.shape[2:])),
            helper.make_node("Transpose", [data + "_up"], list(node.output), perm=[0, 2, 3, 1]),
        ]
        del graph.node[index]
        for offset, item in enumerate(new):
            graph.node.insert(index + offset, item)
        break
    for i in reversed(range(len(model.opset_import))):
        if model.opset_import[i].domain not in ("", "ai.onnx"):
            del model.opset_import[i]
    onnx.checker.check_model(model)
    onnx.save(model, path)


def main(out):
    out = pathlib.Path(out)
    for name, (url, digest) in DOWNLOADS.items():
        data = urllib.request.urlopen(url).read()
        if hashlib.sha256(data).hexdigest() != digest:
            sys.exit(f"checksum mismatch: {url}")
        pathlib.Path(name).write_bytes(data)
    with zipfile.ZipFile("face_landmarker.task") as task:
        for name in ("face_detector.tflite", "face_landmarks_detector.tflite"):
            pathlib.Path(name).write_bytes(task.read(name))
    for name in ("face_detector", "face_landmarks_detector", "selfie"):
        target = out / f"{name}.onnx"
        subprocess.run([sys.executable, "-m", "tf2onnx.convert", "--tflite", f"{name}.tflite",
                        "--output", str(target), "--opset", "17"], check=True)
        if name == "selfie":
            fix_transpose_bias(str(target))


if __name__ == "__main__":
    main(sys.argv[1])
