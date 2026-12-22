"""Listens for the wake phrase in raw microphone audio; run with the private Vosk environment's Python.

Copied from the reference src/happy_bot/wake_worker.py. The daemon's speech/wake.rs
``WakeListener`` starts it as ``python -I -c <this file> <model folder> <phrase>`` and pipes
16 kHz mono 16-bit audio (``pw-record``) into its standard input. Vosk recognises only two things here:
the phrase, or anything else (``[unk]``), so it spends little CPU and cannot turn other speech into
text. Each time the phrase is heard it prints one line, ``wake``, and starts afresh. Nothing is written
anywhere else and no audio is kept. It ends when its input closes.

Vosk's package imports ``srt``, ``requests`` and ``tqdm`` for its model-download and subtitle helpers,
which are not used here; the private environment holds only Vosk and ``cffi`` (wake_word.py
``PACKAGES``: ``srt`` publishes no wheel, and features install wheels only), so empty stand-ins are
put in their place before Vosk is imported.
"""

import json
import sys
import types

for _unused in ("srt", "requests", "tqdm"):
    stand_in = types.ModuleType(_unused)
    stand_in.tqdm = None
    sys.modules.setdefault(_unused, stand_in)

from vosk import KaldiRecognizer, Model, SetLogLevel  # noqa: E402  (after the stand-ins)

CHUNK = 3200  # 0.1 s of 16 kHz 16-bit mono


if __name__ == "__main__":
    model_folder, phrase = sys.argv[1], " ".join(sys.argv[2].lower().split())
    SetLogLevel(-1)
    recognizer = KaldiRecognizer(Model(model_folder), 16000, json.dumps([phrase, "[unk]"]))
    while True:
        audio = sys.stdin.buffer.read(CHUNK)
        if not audio:
            break
        if recognizer.AcceptWaveform(audio):
            heard = json.loads(recognizer.Result()).get("text", "")
        else:
            heard = json.loads(recognizer.PartialResult()).get("partial", "")
        if phrase in heard:
            print("wake", flush=True)
            recognizer.Reset()
