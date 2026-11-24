# Test media (Task 16)

Synthetic `testsrc2` clips, 10 s at 25 fps, one keyframe per second, no B-frames, no audio,
plus three one-second audio tones (V3).
`scripts/gen-media-fixtures.ps1` generates them (once, on a developer machine with an
NVIDIA GPU); tests never encode. MediaMTX republishes them in a loop with `-c copy`.

| File | Codec | Size | Bytes | SHA-256 |
|---|---|---|---|---|
| `hevc-1440p.mp4` | H.265 Main (`hevc_nvenc`) | 2560x1440 | 2600862 | `6c098a7abe72c91ac617034638c4151086aea24e15d445e855aca04223ec51c2` |
| `h264-720p.mp4` | H.264 High (`libopenh264`) | 1280x720 | 2501313 | `b0c025c69882e2f312f16684049d87bb5ed94ccabea8332eabc5679ecd0859b3` |
| `tone-16k-mono.aac` | AAC-LC in ADTS (`aac`), 440 Hz sine, 1 s | 16 kHz mono | 4615 | `f39e15c00363e1880a009e8c7b38726dafcd90b53709e5d4bb8f2ce00352a9c9` |
| `tone-8k.ulaw` | raw G.711 µ-law, 440 Hz sine, 1 s | 8 kHz mono | 8000 | `5016595eb7a0284ae67806e9806b0b74ace3bd48624fa571132453f18e187ca4` |
| `tone-8k.alaw` | raw G.711 A-law, 440 Hz sine, 1 s | 8 kHz mono | 8000 | `10a469c17bc6edb305b71d7f8d062c42c156e749e11aecb1084f05100f05f150` |

The files contain only generated test patterns, so they carry no third-party rights.
