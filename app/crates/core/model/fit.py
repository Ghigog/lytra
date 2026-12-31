"""Fits BEGINS and SINGS in src/align.rs, and checks them on songs that were left out.

    python fit.py <folder>

The folder holds `<song>.wav`, the voice separated from a song by htdemucs, and `<song>.csv`, when its lines are
sung: the `annotations/lines` of https://huggingface.co/datasets/jamendolyrics/jamendolyrics. Also writes a
`<song>.levels` and `<song>.lrc` for `cargo run --release -p lytra-core --example align`. Needs numpy and soundfile.
"""
import csv
import sys
from pathlib import Path

import numpy as np
import soundfile

AROUND = range(-8, 11)
GAP = 5.0  # seconds after which lyrics usually mark that nobody sings


def read(folder):
    songs = {}
    for file in sorted(folder.glob("*.wav")):
        sound, rate = soundfile.read(file)
        step = rate // 10
        count = len(sound) // step
        levels = 10 * np.log10((sound[: count * step].reshape(count, step) ** 2).mean(1) + 1e-9)
        with open(file.with_suffix(".csv")) as lines:
            lines = [(float(r["start_time"]), float(r["end_time"]), r["lyrics_line"]) for r in csv.DictReader(lines)]
        songs[file.stem] = levels, [line for line in lines if line[0] < count / 10]
    return songs


def write(folder, songs):
    for name, (levels, lines) in songs.items():
        (folder / f"{name}.levels").write_text("\n".join(f"{v:.1f}" for v in levels))
        stamp = lambda s: f"[{int(s // 60):02}:{s % 60:05.2f}]"
        text = ""
        for i, (start, end, words) in enumerate(lines):
            text += f"{stamp(start)}{words}\n"
            if i + 1 == len(lines) or lines[i + 1][0] - end > GAP:
                text += f"{stamp(end)}\n"
        (folder / f"{name}.lrc").write_text(text)


def inputs(levels):
    """As `evidence` in align.rs."""
    x = np.clip((levels - np.percentile(levels, 92)) / 20, -1.75, 0.3)
    at = lambda k: x[np.clip(np.arange(len(x)) + k, 0, len(x) - 1)]
    return np.stack([at(k) for k in AROUND] + [at(1) - at(-3), np.ones(len(x))], 1)


def targets(levels, lines):
    begins, sings = np.zeros(len(levels)), np.zeros(len(levels))
    limit = np.clip(2 * np.median(np.diff([line[0] for line in lines])), 6, 12)
    for i, (start, end, _) in enumerate(lines):
        begins[min(round(start * 10), len(begins) - 1)] = 1
        following = lines[i + 1][0] if i + 1 < len(lines) else np.inf
        end = min(end if following - end > GAP else following, start + limit)
        sings[round(start * 10) : round(end * 10)] = 1
    return begins, sings


def regress(x, y):
    """Logistic regression, without the constant for how common it is."""
    w = np.zeros(x.shape[1])
    keep = np.r_[np.ones(len(w) - 1), 1e-6]
    for _ in range(30):
        p = 1 / (1 + np.exp(-x @ w))
        w -= np.linalg.solve((x * (p * (1 - p))[:, None]).T @ x + np.diag(keep), x.T @ (p - y) + keep * w)
    w[-1] -= np.log(y.mean() / (1 - y.mean()))
    return w


def fit(songs):
    x = np.concatenate([inputs(levels) for levels, _ in songs])
    y = [np.concatenate(part) for part in zip(*(targets(*song) for song in songs))]
    return [regress(x, part) for part in y]


if __name__ == "__main__":
    folder = Path(sys.argv[1])
    songs = read(folder)
    write(folder, songs)
    left_out = sys.argv[2] if len(sys.argv) > 2 else None
    for name, weights in zip(("BEGINS", "SINGS"), fit([s for n, s in songs.items() if n != left_out])):
        print(f"const {name}: [f32; INPUTS] = [{', '.join(f'{w:.3f}' for w in weights)}];")
