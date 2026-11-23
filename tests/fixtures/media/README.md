# Test media (Task 16)

Synthetic `testsrc2` clips, 10 s at 25 fps, one keyframe per second, no B-frames, no audio.
`scripts/gen-media-fixtures.ps1` generates them (once, on a developer machine with an
NVIDIA GPU); tests never encode. MediaMTX republishes them in a loop with `-c copy`.

| File | Codec | Size | Bytes | SHA-256 |
|---|---|---|---|---|
| `hevc-1440p.mp4` | H.265 Main (`hevc_nvenc`) | 2560x1440 | 2600862 | `6c098a7abe72c91ac617034638c4151086aea24e15d445e855aca04223ec51c2` |
| `h264-720p.mp4` | H.264 High (`libopenh264`) | 1280x720 | 2501313 | `b0c025c69882e2f312f16684049d87bb5ed94ccabea8332eabc5679ecd0859b3` |

The files contain only generated test patterns, so they carry no third-party rights.
