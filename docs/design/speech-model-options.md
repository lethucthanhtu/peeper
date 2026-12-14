# Speech model options for ADR-0079 S6

Status: option note, not a decision. No speech feature ships before counsel approves (ADR-0079 owner decision 5).

Related decision: [ADR-0079](../adr/0079-audio-intelligence-talk-detection-captions-ducking.md), slice S6 (STT bake-off and Windows link audit).

Research date: 2026-12-13. No model file was downloaded for this note.

## Rules for a candidate

- The model runs locally on the Windows CPU. No cloud STT (owner decision 3).
- The shipped model licence must be verified and permissive (MIT, Apache-2.0, BSD or similar). NC, ND and unverified licences are excluded (owner decision 1).
- A permissive weight licence does not prove that the training data is redistributable. The table records the training data separately.
- AUD-22 needs Vietnamese WER of 15% or less (provisional). CER and per-codec results are also reported.
- A model above 80 MB goes in an optional pack, not in the installer.

## Candidates

Sizes: Whisper sizes are exact byte counts of the quantised ggml files in the [whisper.cpp model tree](https://huggingface.co/ggerganov/whisper.cpp/tree/main). PhoWhisper sizes are the fp32 `pytorch_model.bin` on Hugging Face, not an installer size. A conversion to ggml or CTranslate2 changes the size and needs its own measurement and licence review.

| Model | Size on disk | Licence (URL) | Training data | Vietnamese accuracy (source) | Verdict |
|---|---:|---|---|---|---|
| Whisper tiny q5_1 | 32,152,673 B (30.7 MiB) | MIT, code and weights: [LICENSE](https://github.com/openai/whisper/blob/main/LICENSE); runtime MIT: [whisper.cpp](https://github.com/ggml-org/whisper.cpp) | "Large, diverse audio dataset". No per-corpus redistribution licence. [Model card](https://github.com/openai/whisper/blob/main/model-card.md) | No Vietnamese WER published in a table. Measure in S6. [Source](https://github.com/openai/whisper#available-models-and-languages) | Ship candidate |
| Whisper tiny q8_0 | 43,537,433 B (41.5 MiB) | MIT, as above | As above | Not published. Measure in S6 | Ship candidate |
| Whisper base q5_1 | 59,707,625 B (56.9 MiB) | MIT, as above | As above | Not published. Measure in S6 | Optional pack candidate |
| Whisper base q8_0 | 81,768,585 B (78.0 MiB) | MIT, as above | As above | Not published. Measure in S6 | Optional pack candidate |
| Whisper small q5_1 | 190,085,487 B (181.3 MiB) | MIT, as above | As above | Not published. Measure in S6 | Optional pack candidate |
| Whisper small q8_0 | 264,464,607 B (252.2 MiB) | MIT, as above | As above | Not published. Measure in S6 | Optional pack candidate |
| Whisper large-v3-turbo q5_0 | 574,041,195 B (547.4 MiB) | MIT, as above | As above | Not published. Upper-bound benchmark only | Benchmark only, not a default |
| Whisper large-v3-turbo q8_0 | 874,188,075 B (833.7 MiB) | MIT, as above | As above | Not published | Exclude |
| PhoWhisper-tiny | about 144 MiB (fp32) | BSD-3-Clause in the [model card](https://huggingface.co/vinai/PhoWhisper-tiny) | 843.79 h of Vietnamese, part of it private. Redistribution terms for the private part are not stated: provenance is partial. [Repo](https://github.com/VinAIResearch/PhoWhisper), [paper](https://arxiv.org/abs/2406.02555) | CMV-Vi 19.05%, VIVOS 10.41%, VLSP-T1 20.74%, VLSP-T2 49.85%. [Repo](https://github.com/VinAIResearch/PhoWhisper) | Exclude; reference only |
| PhoWhisper-base | about 277 MiB (fp32) | BSD-3-Clause: [model card](https://huggingface.co/vinai/PhoWhisper-base) | Same private-data caveat | CMV-Vi 16.19%, VIVOS 8.46%, VLSP-T1 19.70%, VLSP-T2 43.01% | Exclude; reference only |
| PhoWhisper-small | 967,102,729 B (922.3 MiB, fp32) | BSD-3-Clause: [model card](https://huggingface.co/vinai/PhoWhisper-small) | Same private-data caveat | CMV-Vi 11.08%, VIVOS 6.33%, VLSP-T1 15.93%, VLSP-T2 32.96% | Accuracy reference; optional-pack experiment only |
| PhoWhisper-medium | about 2.91 GiB (fp32) | BSD-3-Clause: [model card](https://huggingface.co/vinai/PhoWhisper-medium) | Same private-data caveat | CMV-Vi 8.27%, VIVOS 4.97%, VLSP-T1 14.12%, VLSP-T2 26.85% | Exclude; reference only |
| PhoWhisper-large | about 5.89 GiB (fp32) | BSD-3-Clause: [model card](https://huggingface.co/vinai/PhoWhisper-large) | Same private-data caveat | CMV-Vi 8.14%, VIVOS 4.67%, VLSP-T1 13.75%, VLSP-T2 26.68% | Exclude; reference only |
| `sherpa-onnx-zipformer-vi-2025-04-20` (`zzasdf/viet_iter3_pseudo_label`) | about 68.0 MiB (int8 encoder 70,876,129 B plus decoder, joiner, tokens) | Apache-2.0 tag in the [model card](https://huggingface.co/zzasdf/viet_iter3_pseudo_label); runtime Apache-2.0: [sherpa-onnx LICENSE](https://github.com/k2-fsa/sherpa-onnx/blob/master/LICENSE) | Unverified. The card README is empty and `meta.yaml` is 12 bytes. No corpus, speakers or data licence is stated | Unverified. No WER in the card or the [sherpa model index](https://k2-fsa.github.io/sherpa/onnx/) for this tag | Exclude until provenance and accuracy are documented |

Notes:

- No PhoWhisper size meets AUD-22 on all corpora. Every size misses VLSP-T2.
- Whisper runs through whisper.cpp (C/C++) with Rust FFI on the Windows CPU. PhoWhisper has no official ggml file. A community conversion needs its own checksum and licence review.
- Do not infer accuracy for the sherpa tag from `hynt/Zipformer-30M-RNNT-6000h`. That model is CC BY-NC-ND 4.0 and stays excluded (ADR-0079 option A).
- The upstream whisper.cpp [models README](https://github.com/ggml-org/whisper.cpp/blob/master/models/README.md) lists the unquantised sizes: tiny 75 MiB, base 142 MiB, small 466 MiB, large-v3-turbo 1.5 GiB.

## Recommendation

Start S6 with Whisper tiny q5_1 and tiny q8_0. Then test Whisper base q5_1 as the first optional-pack candidate.

Reasons:

- They are the only verified permissive, multilingual, CPU-capable options near the 80 MB limit.
- whisper.cpp is a well-supported runtime on Windows.

Exclude the exact `sherpa-onnx-zipformer-vi-2025-04-20` tag until its author documents the training-data provenance and licences. The Apache-2.0 tag alone is not sufficient.

Use PhoWhisper as an accuracy reference only. Its fp32 files are far above the product budget. The redistribution terms for its private training data are not fully stated.

Decision rules after the bake-off:

1. Tiny (q5_1 or q8_0) meets AUD-22 on the locked corpus and the CPU RTF gate: ship it in the installer.
2. Tiny fails and base q5_1 passes: ship base q5_1 (56.9 MiB) as the optional pack.
3. Only base q8_0 or a larger model passes: use the optional pack and report the measured installer and runtime cost. Do not bundle it by default.
4. No model passes: do not weaken the licence gate and do not adopt the unverified zipformer. Revisit the PhoWhisper conversion and provenance, or defer B2.

## What the S6 spike must measure

- WER (target 15% or less) and CER on the locked Vietnamese caption set. Split by G.711 8 kHz and AAC, by accent and by noise. Give confidence intervals.
- The same utterances for tiny q5_1, tiny q8_0, base q5_1 and base q8_0. Add a PhoWhisper reference only if the conversion is legally and technically reproducible.
- p50 and p95 latency from the end of the utterance, in the ADR buckets: under 3 s, 3-10 s, over 10 s. Count skipped and expired jobs.
- Real-time factor and peak private RAM on the Windows CPU for 1, 2 and 4 cameras. Check aggregate RTF 0.8 or less and the 250 MB budget for one camera.
- Cold start and load time, binary and DLL dependencies, offline build reproducibility, and the EXE and MSI size change. Check that whisper.cpp links statically, with no second runtime DLL.
- The SHA-256 of each model file, the conversion tool revision, the quantisation command and the `THIRD_PARTY_NOTICES` text. For PhoWhisper, also record the licence of the converted output and the open private-data issue.
- Captions stay local: no network access, no automatic audio or transcript files. The camera association stays correct under queue drops, reconnect, cancellation and two cameras at the same time.
