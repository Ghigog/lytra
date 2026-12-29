"""Makes the test song and measures how much voice and music a recording holds."""
import base64
import json
import sys
import wave

import numpy as np

RATE = 44100


def read(path):
    with wave.open(path) as f:
        assert f.getframerate() == RATE and f.getsampwidth() == 2, path
        data = np.frombuffer(f.readframes(f.getnframes()), "<i2").reshape(-1, f.getnchannels())
    return data.mean(axis=1) / 32768


def write(path, mono):
    with wave.open(path, "wb") as f:
        f.setnchannels(2), f.setsampwidth(2), f.setframerate(RATE)
        f.writeframes((np.repeat(mono[:, None], 2, 1).clip(-1, 1) * 32767).astype("<i2").tobytes())


def make(folder):
    voice = read(f"{folder}/say.wav")
    voice = np.concatenate([np.zeros(RATE), voice / np.abs(voice).max() * 0.45, np.zeros(RATE)])
    t = np.arange(len(voice)) / RATE
    music = np.zeros(len(voice))
    beat = 0.5
    chords = [(110, 220, 277.2, 329.6), (87.3, 220, 261.6, 349.2), (130.8, 196, 261.6, 329.6), (98, 196, 246.9, 293.7)]
    noise = np.random.default_rng(1).standard_normal(len(voice))
    for n in range(int(t[-1] / beat)):
        part = slice(int(n * beat * RATE), int((n + 1) * beat * RATE))
        at = t[part] - n * beat
        for note in chords[n // 4 % 4]:
            for harmonic in range(1, 6):
                music[part] += 0.05 / harmonic * np.sin(2 * np.pi * note * harmonic * at) * np.exp(-3 * at)
        music[part] += 0.4 * np.sin(2 * np.pi * (50 + 60 * np.exp(-30 * at)) * at) * np.exp(-12 * at) * (n % 2 == 0)
        music[part] += 0.12 * noise[part] * np.exp(-25 * at) * (n % 2 == 1)
    for name, sound in [("voice", voice), ("music", music), ("mix", voice + music)]:
        write(f"{folder}/{name}.wav", sound)


def align(recording, reference):
    """The delay of `reference` in `recording`, in samples."""
    size = 1 << int(np.ceil(np.log2(len(recording) + len(reference))))
    found = np.fft.irfft(np.fft.rfft(recording, size) * np.conj(np.fft.rfft(reference, size)), size)
    at = int(np.argmax(np.abs(found)))
    return at if at < len(recording) else at - size


def levels(folder, path):
    """How loud voice and music are in the recording, in dB against the original song."""
    recording = read(path)
    print(f"loudest sample {np.abs(recording).max():.4f}, {len(recording) / RATE:.1f} s")
    voice, music = read(f"{folder}/voice.wav"), read(f"{folder}/music.wav")
    delay = align(recording, music)
    recording = np.concatenate([np.zeros(max(0, -delay)), recording[max(0, delay):]])[: len(music)]
    recording = np.pad(recording, (0, len(music) - len(recording)))
    # Per frequency band and moment, so that small time shifts do not matter.
    def spectrum(x):
        frames = np.lib.stride_tricks.sliding_window_view(x, 2048)[::1024] * np.hanning(2048)
        return np.abs(np.fft.rfft(frames)) ** 2
    r, v, m = spectrum(recording), spectrum(voice), spectrum(music)
    only_voice, only_music = v > 30 * m + 1e-3, m > 30 * v + 1e-3
    db = lambda now, before: 10 * np.log10(now.sum() / before.sum() + 1e-12)
    return db(r[only_voice], v[only_voice]), db(r[only_music], m[only_music]), delay / RATE


def steady(path, allowed):
    """Fails if the recording is silent for longer than `allowed` seconds at a time."""
    recording = read(path)
    loud = [np.sqrt((recording[at : at + RATE // 2] ** 2).mean()) > 0.002 for at in range(0, len(recording) - RATE // 2, RATE // 2)]
    print("".join("#" if x else "." for x in loud), "(half seconds, # is sound)")
    longest = max(map(len, "".join("#" if x else "." for x in loud).split("#"))) / 2
    print(f"{len(recording) / RATE:.0f} s recorded, longest silence {longest} s")
    if longest > allowed or not loud[-1] and not any(loud[-8:]):
        sys.exit("FAIL: the sound stayed away")


def singer(folder):
    """The song three times over, as a score needs a while of singing, and the
    voice in it as LYTRA_SINGER takes it: 16 kHz, 32-bit floats. Twice as loud,
    as a singer is nearer to the microphone than the speakers are."""
    write(f"{folder}/long-mix.wav", np.tile(read(f"{folder}/mix.wav"), 3))
    voice = np.tile(read(f"{folder}/voice.wav"), 3)
    size = len(voice) * 16000 // RATE
    spectrum = np.fft.rfft(voice)[: size // 2 + 1]
    (2 * np.fft.irfft(spectrum, size) * size / len(voice)).astype("<f4").tofile(f"{folder}/singer.f32")


def unpack(folder, log):
    """Puts the sound in the helper's reports into files for the scoring example."""
    parts = {"voice": {}, "played": {}, "sound": {}}
    for line in open(log):
        if '"at"' in line:
            report = json.loads(line)
            for name in parts.keys() & report.keys():
                parts[name][report["at"]] = np.frombuffer(base64.b64decode(report[name]), "<i2")
    start = max(min(pieces) for pieces in parts.values())
    for name, pieces in parts.items():
        end = max(at + len(piece) for at, piece in pieces.items())
        whole = np.zeros(end - min(min(pieces), start), "<f4")
        for at, piece in pieces.items():
            whole[at - min(min(pieces), start) :][: len(piece)] = piece / 32768
        whole = whole[start - min(min(pieces), start) :]
        whole.tofile(f"{folder}/{name}.f32")
        parts[name] = whole
        print(f"{name}: {len(pieces)} pieces from {min(pieces)}, {len(whole) / 16000:.1f} s, loudest {np.abs(whole).max():.3f}")
    size = min(len(parts["played"]), len(parts["sound"]))
    played, sound = (np.fft.rfft(parts[name][:size], 2 * size) for name in ("played", "sound"))
    late = np.fft.irfft(sound * played.conj())
    late = int(np.argmax(np.abs(late)))
    print(f"the microphone heard it {(late if late < size else late - 2 * size) / 16:.1f} ms late")


if __name__ == "__main__":
    if sys.argv[1] in ("singer", "unpack"):
        {"singer": singer, "unpack": unpack}[sys.argv[1]](*sys.argv[2:])
        sys.exit()
    if sys.argv[1] == "steady":
        steady(sys.argv[2], 16)
        sys.exit()
    folder = sys.argv[2]
    if sys.argv[1] == "make":
        make(folder)
        voice, music, _ = levels(folder, f"{folder}/mix.wav")
        print(f"song itself: voice {voice:+.1f} dB, music {music:+.1f} dB")
    else:
        voice, music, delay = levels(folder, sys.argv[3])
        print(f"{sys.argv[3]}: voice {voice:+.1f} dB, music {music:+.1f} dB, {delay:.2f} s in")
        if sys.argv[1] == "check" and (voice - music > -10 or music < -6):
            sys.exit("FAIL: the voice should be at least 10 dB quieter against the music, and the music should stay")
