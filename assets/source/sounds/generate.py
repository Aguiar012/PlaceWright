"""Makes sound-effect takes with MOSS-SoundEffect v2.0.

    python generate.py <clips.json> <out folder> [name ...]

`clips.json` is a list of {"name", "prompt", "seconds", "seeds": [..], "steps"?}.
Each take is written as it comes from the model, 48 kHz mono, to
<out>/<name>.<seed>.wav. Takes already there are kept.
"""
import json
import os
import sys

os.environ.setdefault("TORCHDYNAMO_DISABLE", "1")

import soundfile as sf
import torch
from moss_soundeffect_v2 import MossSoundEffectPipeline

MODEL = os.environ.get("MOSS_SOUNDEFFECT", "models/moss-soundeffect-v2.0")  # the folder of the model's files


def main():
    clips = json.load(open(sys.argv[1], encoding="utf-8"))
    out = sys.argv[2]
    only = set(sys.argv[3:])
    os.makedirs(out, exist_ok=True)
    todo = []
    for clip in clips:
        if "prompt" not in clip or (only and clip["name"] not in only):
            continue
        for seed in clip.get("seeds", [1, 2, 3]):
            path = f"{out}/{clip['name']}.{seed}.wav"
            if not os.path.exists(path):
                todo.append((clip, seed, path))
    if not todo:
        print("nothing to make")
        return
    pipe = MossSoundEffectPipeline.from_pretrained(MODEL, torch_dtype=torch.bfloat16, device="cuda")
    for i, (clip, seed, path) in enumerate(todo):
        audio = pipe(
            prompt=clip["prompt"],
            seconds=float(clip["seconds"]),
            num_inference_steps=int(clip.get("steps", 100)),
            cfg_scale=float(clip.get("cfg", 4.0)),
            seed=seed,
        )
        wave = audio[0].detach().float().cpu().numpy()
        sf.write(path, wave.T, pipe.sample_rate, subtype="PCM_16")
        print(f"{i + 1}/{len(todo)} {path}", flush=True)


if __name__ == "__main__":
    main()
