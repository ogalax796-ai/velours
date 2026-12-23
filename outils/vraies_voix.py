"""Makes assets/vraies-voix.1.bin and .2.bin, the real voices, from the three files of Beatrice 2
(https://huggingface.co/fierce-cats/beatrice-trainer, folder assets/pretrained, MIT).

    python outils/vraies_voix.py folder-of-the-three-files assets

Matrices are turned into bytes, with one scale per input. What only prepares a layer is folded into
the next one. Everything is written in the order in which src/actor.rs reads it. Two files, because
GitHub's page takes small ones. Needs numpy only: the checkpoints are read here by hand, and nothing
in them can run.
"""
import collections
import gzip
import io
import pickle
import sys
import zipfile

import numpy as np

# Who speaks, among the 200 readers of LibriTTS-R: six women, then six men. The ones a speech
# recogniser understands best in French, and whose throats are clearly of one kind.
READERS = [159, 6, 94, 18, 122, 93, 187, 146, 31, 81, 171, 8]
KINDS = {'FloatStorage': np.float32, 'HalfStorage': np.float16, 'LongStorage': np.int64, 'IntStorage': np.int32,
         'BoolStorage': np.bool_, 'DoubleStorage': np.float64, 'ByteStorage': np.uint8}


def load(data):
    z = zipfile.ZipFile(io.BytesIO(data))
    root = next(n for n in z.namelist() if n.endswith('data.pkl'))[:-8]

    def tensor(storage, offset, size, stride, *_):
        kind, key = storage
        x = np.frombuffer(z.read(root + 'data/' + key), kind)[offset:]
        return np.lib.stride_tricks.as_strided(x, size, [s * x.itemsize for s in stride]).copy()

    class Nothing:
        def __init__(self, *a, **k): pass
        def __setstate__(self, _): pass
        def __call__(self, *a): return self

    class Safe(pickle.Unpickler):
        def find_class(self, module, name):
            if name in KINDS:
                return KINDS[name]
            if name == '_rebuild_tensor_v2':
                return tensor
            if name == '_rebuild_parameter':
                return lambda t, *_: t
            return collections.OrderedDict if name == 'OrderedDict' else Nothing

        def persistent_load(self, p):
            return p[1], p[2]
    return Safe(z.open(root + 'data.pkl')).load()


class Part:
    def __init__(self, d, at=''): self.d, self.at = d, at
    def __getitem__(self, k): return np.asarray(self.d[self.at + k], np.float32)
    def __contains__(self, k): return self.at + k in self.d
    def sub(self, k): return Part(self.d, self.at + k)


out = bytearray()


def plain(x): out.extend(np.ascontiguousarray(x, np.float32).tobytes())


def matrix(w):
    """w: outputs, inputs."""
    scale = np.abs(w).max(0) / 127
    scale[scale == 0] = 1
    plain(scale)
    # Panels of 32 outputs, inside which inputs go by pairs: the order in which the processor reads them.
    w = np.pad(np.round(w / scale).astype(np.int8), ((0, -len(w) % 32), (0, 0)))
    out.extend(w.reshape(len(w) // 32, 32, -1, 2).transpose(0, 2, 1, 3).tobytes())


def weight_norm(p, name):
    g, v = p[name + '.weight_g'], p[name + '.weight_v']
    return v * g / np.sqrt((v ** 2).sum((1, 2), keepdims=True))


def standard(p, name):
    w, g = p[name + '.weight'], p[name + '.gain']
    axes = tuple(range(1, w.ndim))
    return g / np.sqrt(np.prod(w.shape[1:]) * w.var(axes, ddof=1, keepdims=True) + 1e-8) * (w - w.mean(axes, keepdims=True))


def taps(w, b):
    for k in range(w.shape[2]):
        matrix(w[:, :, k])
    plain(b)


def stack(p, blocks, std=False, before=None):
    w, b = (standard(p, 'embed') if std else p['embed.weight']), p['embed.bias']
    if before is not None:
        b = b + (before[1][None, :, None] * w).sum((1, 2))
        w = w * before[0][None, :, None]
    taps(w, b)
    if not std:
        plain(p['norm.weight']), plain(p['norm.bias'])
    for i in range(blocks):
        block(p.sub(f'convnext.{i}.'), std)
    if not std:
        plain(p['final_layer_norm.weight']), plain(p['final_layer_norm.bias'])


def folded(w, b, norm, shift): return w * norm[None], b + w @ shift


def block(p, std):
    if 'attn_norm.weight' in p:
        own = 'mha.in_proj_weight' in p
        w, b = (p['mha.in_proj_weight'], p['mha.in_proj_bias']) if own else (p['mha.q_projection.weight'], p['mha.q_projection.bias'])
        w, b = folded(w, b, p['attn_norm.weight'], p['attn_norm.bias'])
        matrix(w), plain(b)
        name = 'mha.out_proj' if own else 'mha.out_projection'
        matrix(p[name + '.weight']), plain(p[name + '.bias'])
        if not own:
            matrix(p['mha.kv_projection.weight']), plain(p['mha.kv_projection.bias'])
    of = standard if std else (lambda p, n: p[n + '.weight'])
    each, wide, wide_b, back, back_b = of(p, 'dwconv')[:, 0], of(p, 'pwconv1'), p['pwconv1.bias'], of(p, 'pwconv2'), p['pwconv2.bias']
    if 'pre_scale' in p:
        each = each * p['pre_scale']
        back, back_b = (x * p['post_scale'] * p['post_scale_weight'] for x in (back, back_b))
    if not std:
        wide, wide_b = folded(wide, wide_b, p['norm.weight'], p['norm.bias'])
        back, back_b = back * p['gamma'][:, None], back_b * p['gamma']
    plain(each.T), plain(p['dwconv.bias'])
    matrix(wide), plain(wide_b), matrix(back), plain(back_b)


def main(folder, to):
    read = lambda name: open(f'{folder}/{name}', 'rb').read()
    p = Part(load(read('122_checkpoint_03000000.pt'))['phone_extractor'])
    for i in range(6):
        w = weight_norm(p, f'feature_extractor.conv{i}')
        plain(w.transpose(2, 1, 0)) if i == 0 else [matrix(w[:, :, k]) for k in range(w.shape[2])]
    before = p['feature_projection.norm.weight'], p['feature_projection.norm.bias']
    stack(p.sub('backbone.'), 20, before=before)
    matrix(weight_norm(p, 'head')[:, :, 0]), plain(p['head.bias'])

    p = Part(load(read('104_3_checkpoint_00300000.pt'))['pitch_estimator'])
    for name in ('instfreq_embed_0', 'instfreq_embed_1', 'corr_embed_0', 'corr_embed_1'):
        matrix(p[name + '.weight'][:, :, 0]), plain(p[name + '.bias'])
    stack(p.sub('backbone.'), 9)
    matrix(p['head.weight'][:, :, 0]), plain(p['head.bias'])

    p = Part(load(gzip.decompress(read('151_checkpoint_libritts_r_200_02750000.pt.gz')))['net_g'])
    matrix(p['embed_phone.weight'][:, :, 0]), plain(p['embed_phone.bias'])
    matrix(p['embed_pitch_features.weight'][:, :, 0]), plain(p['embed_pitch_features.bias'])
    plain(p['embed_formant_shift.weight'])
    v = p.sub('vocoder.')
    stack(v.sub('prenet.'), 4)
    for name, blocks in (('ir_generator', 2), ('aperiodicity_generator', 1), ('post_filter_generator', 1)):
        scale = v[{'ir_generator': 'ir_scale', 'aperiodicity_generator': 'aperiodicity_scale'}.get(name, 'post_filter_scale')]
        stack(v.sub(name + '.'), blocks, True)
        matrix(standard(v, name + '_post')[:, :, 0] * scale)
        if name + '_post.bias' in v:
            plain(v[name + '_post.bias'] * scale)
    plain(v['ir_window'])
    kv = p['key_value_speaker_embedding.weight']
    for who in READERS:
        plain(p['embed_speaker.weight'][who])
        x = kv[who].reshape(384, 128)
        scale = np.abs(x).max(0) / 127
        plain(scale)
        out.extend(np.round(x / scale).astype(np.int8).tobytes())
    half = len(out) // 2
    for i, piece in enumerate((out[:half], out[half:])):
        open(f'{to}/vraies-voix.{i + 1}.bin', 'wb').write(piece)
    print(len(out), 'octets')


if __name__ == '__main__':
    main(*sys.argv[1:])
