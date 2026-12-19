"""Transcribes one WAV recording with the private CPU dictation engine (pywhispercpp).

Copied from the reference src/happy_bot/whisper_worker.py. The daemon's
speech/transcribe.rs runs it as ``python -I -c <this file> <model> <recording> <language>``
with the ``pywhispercpp==1.5.1`` environment's Python and prints the text it heard.
"""
import sys

from pywhispercpp.model import Model


if __name__ == "__main__":
    model, recording, language = sys.argv[1:]
    recognizer = Model(model, language=language or "auto", print_progress=False, print_realtime=False)
    print(" ".join(segment.text.strip() for segment in recognizer.transcribe(recording)))
