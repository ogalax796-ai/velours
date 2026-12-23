"""Makes assets/voix.bin, the weights of the noise removal, from DeepFilterNet3_onnx.tar.gz
(https://github.com/Rikorose/DeepFilterNet, MIT or Apache-2.0).

    python outils/voix.py folder-of-the-unpacked-archive assets/voix.bin

Matrices are turned into bytes, with one scale per input: four times smaller, and the voice that
comes out is the same. Everything is written in the order in which src/clean.rs reads it.
Needs numpy only: the ONNX file is read here by hand.
"""
import struct
import sys

import numpy as np

TYPES = {1: np.float32, 6: np.int32, 7: np.int64, 9: np.bool_, 11: np.float64}


def varint(b, i):
    r = s = 0
    while True:
        c = b[i]
        i, r, s = i + 1, r | (c & 127) << s, s + 7
        if c < 128:
            return r, i


def fields(b):
    i = 0
    while i < len(b):
        k, i = varint(b, i)
        if k & 7 == 0:
            v, i = varint(b, i)
        else:
            n, i = (8, i) if k & 7 == 1 else (4, i) if k & 7 == 5 else varint(b, i)
            v, i = b[i:i + n], i + n
        yield k >> 3, v


def tensor(b):
    dims, kind, name, data = [], 1, "", b""
    for f, v in fields(b):
        if f == 1:
            dims.append(v)
        elif f == 2:
            kind = v
        elif f == 8:
            name = v.decode()
        elif f in (4, 9):
            data = v
    return name, np.frombuffer(data, TYPES[kind]).reshape(dims)


def weights(path):
    """Every constant of the graph by name."""
    found = {}
    graph = next(v for f, v in fields(open(path, "rb").read()) if f == 7)
    for f, v in fields(graph):
        if f == 5:
            name, a = tensor(v)
            found[name] = a
        elif f == 1:
            node = list(fields(v))
            if (4, b"Constant") in node:
                out = next(x for k, x in node if k == 2).decode()
                for k, x in node:
                    if k == 5:
                        found |= {out: tensor(y)[1] for g, y in fields(x) if g == 5}
    return found


out = bytearray()


def plain(a):
    out.extend(np.asarray(a, np.float32).tobytes())


def matrix(a):
    """`a` is [inputs, outputs]."""
    scale = np.maximum(np.abs(a).max(axis=1), 1e-12) / 127
    plain(scale)
    out.extend(np.round(a / scale[:, None]).astype(np.int8).tobytes())


def grouped(a):
    matrix(a.reshape(-1, a.shape[2]))


def gru(w, r, b):
    matrix(w[0].T)
    matrix(r[0].T)
    plain(b[0])


def conv(w, first, second, bias):
    """One small filter a channel, then a mix of the channels."""
    plain(w[first][:, 0].reshape(w[first].shape[0], -1).T)
    matrix(w[second][:, :, 0, 0].T)
    plain(w[bias])


folder, target = sys.argv[1:]
enc, erb, df = (weights(f"{folder}/{n}.onnx") for n in ("enc", "erb_dec", "df_dec"))

plain(enc["onnx::Conv_282"][:, 0].reshape(64, 9).T)
plain(enc["onnx::Conv_283"])
conv(enc, "erb_conv1.0.weight", "onnx::Conv_285", "onnx::Conv_286")
conv(enc, "erb_conv2.0.weight", "onnx::Conv_288", "onnx::Conv_289")
conv(enc, "erb_conv3.0.weight", "onnx::Conv_291", "onnx::Conv_292")
conv(enc, "df_conv0.1.weight", "onnx::Conv_294", "onnx::Conv_295")
conv(enc, "df_conv1.0.weight", "onnx::Conv_297", "onnx::Conv_298")
grouped(enc["df_fc_emb.0.weight"])
grouped(enc["emb_gru.linear_in.0.weight"])
gru(*(enc[f"/emb_gru/Constant_{i}_output_0"] for i in (3, 4, 5)))
grouped(enc["emb_gru.linear_out.0.weight"])
plain(enc["onnx::MatMul_337"])
plain(enc["lsnr_fc.0.bias"])

grouped(erb["emb_gru.linear_in.0.weight"])
gru(*(erb[f"/emb_gru/Constant_{i}_output_0"] for i in (3, 4, 5)))
gru(*(erb[f"/emb_gru/Constant_{i}_output_0"] for i in (9, 10, 11)))
grouped(erb["emb_gru.linear_out.0.weight"])
for skip, up in ((288, "convt3"), (294, "convt2"), (300, "convt1")):
    plain(erb[f"onnx::Conv_{skip}"])
    plain(erb[f"onnx::Conv_{skip + 1}"])
    conv(erb, f"{up}.0.weight", f"onnx::Conv_{skip + 3}", f"onnx::Conv_{skip + 4}")
plain(erb["onnx::Conv_306"])
plain(erb["onnx::Conv_307"])
plain(erb["onnx::Conv_309"][0, :, 0].T)
plain(erb["onnx::Conv_310"])

grouped(df["df_gru.linear_in.0.weight"])
gru(*(df[f"onnx::GRU_{i}"] for i in (291, 292, 293)))
gru(*(df[f"onnx::GRU_{i}"] for i in (311, 312, 313)))
grouped(df["df_skip.weight"])
plain(df["df_convp.1.weight"][:, :, :, 0].transpose(0, 2, 1))
plain(df["onnx::Conv_268"][:, :, 0, 0].T)
plain(df["onnx::Conv_269"])
grouped(df["df_out.0.weight"])
open(target, "wb").write(out)
print(len(out), "bytes")
