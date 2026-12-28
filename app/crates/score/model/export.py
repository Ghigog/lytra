"""Writes swift-f0.bin from the model.onnx in the Python package swift-f0 0.3.0.

    pip install onnx swift-f0==0.3.0
    python export.py <site-packages>/swift_f0/model.onnx swift-f0.bin

The file is little-endian 32-bit floats: for each of the three spectrograms
(windows of 1024, 2048 and 512 samples) the number of filter entries, then their
bin * 128 + band, then their weights; then the convolutions' weights and biases in
the order src/pitch.rs reads them; then the natural logarithms of the 95 pitches.
"""
import sys

import numpy as np
import onnx
from onnx import numpy_helper

graph = onnx.load(sys.argv[1]).graph
values = {t.name: numpy_helper.to_array(t) for t in graph.initializer}
out = []
for node in graph.node:
    if node.op_type == "ScatterElements":
        index, weight = values[node.input[1]], values[node.input[2]]
        out += [np.array([len(index)]), index, weight]
for node in graph.node:
    if node.op_type == "Conv":
        print(node.input[1], values[node.input[1]].shape)
        out += [values[node.input[1]], values[node.input[2]]]
# The last lookup in the graph turns a step into the logarithm of its pitch.
out.append(next(v for v in values.values() if v.shape == (95,) and v.dtype == np.float64))
np.concatenate([np.ravel(a).astype("<f4") for a in out]).tofile(sys.argv[2])
