# Depth and ground-segmentation models for the P0c helper

Status: research, 2026-12-09. Read-only web research. No model was downloaded or run.
This is not legal advice. The licence reading below should go to the lawyer role before any ship decision.

## Purpose and constraints

Task H1 (P0c) would add an opt-in helper. It would run a monocular metric depth model and a ground
segmentation model as ONNX on the pure-Rust `tract` CPU runtime. Depth is only a scale prior and an
obstacle hint (spec §9.2). The rule (ADR 0064, decision 8) is strict. The code, the weights and the
training data must all be MIT / Apache-2.0 / BSD or equivalently permissive and redistributable.
Non-commercial or research-only terms anywhere in the chain exclude the model. Other limits: ONNX
download at most 400 MB (O2), peak RAM on tract at most 1.5 GB.

Short result: no depth candidate passes. No ground-segmentation candidate passes. Every depth model
that works outdoors was trained on at least one non-commercial dataset.

## Summary table: depth

| Model | Code licence | Weights licence | Training data and its terms | ONNX size | Expected tract fit / peak RAM | Verdict |
|---|---|---|---|---|---|---|
| Depth Anything V2 Metric-Outdoor Small (24.8M) | Apache-2.0 | Apache-2.0 on the original repo card; no licence field on the `-hf` card | Fine-tuned on Virtual KITTI 2 (CC BY-NC-SA 3.0, non-commercial). Backbone model also saw VKITTI2, Hypersim (CC BY-SA 3.0) and unlabeled real images | about 99 MB fp32 (community export), 25-50 MB quantised | ViT-S/DINOv2 + DPT head. Fixed 518 px export is plausible. No tract proof found. Est. 0.5-1.0 GB, seconds per frame | **Excluded** (NC training data) |
| MoGe-2 ViT-S normal (35M) | MIT (DINOv2 part Apache-2.0) | MIT on the HF card | 24 datasets, "publicly available for academic use". Includes Waymo (non-commercial licence). Also ARKitScenes, ScanNet++, Argoverse 2 and others with research terms | 141 MB fp32 (official export) | Official ONNX has dynamic shapes and a `num_tokens` input. Higher tract risk. Needs Rust post-processing. Est. 0.6-1.2 GB | **Excluded** (NC training data) |
| Depth Anything V2 Small, relative (24.8M) | Apache-2.0 | Apache-2.0 | 595K synthetic images: BlendedMVS, Hypersim (CC BY-SA), IRS, TartanAir, **VKITTI2 (NC)**. 62M real unlabeled images for pseudo-labels (research-only terms for some, not checked one by one) | 99 MB fp32, 27 MB int8 (onnx-community) | Same as row 1. Relative depth only, no metric scale | **Excluded** (VKITTI2 in the chain; also no metric scale) |

## Summary table: ground segmentation

| Model | Code licence | Weights licence | Training data and its terms | ONNX size | Expected tract fit / peak RAM | Verdict |
|---|---|---|---|---|---|---|
| SegFormer-B0 ADE20K (3.75M) | NVIDIA Source Code License: **non-commercial** (research or evaluation only) | "other" = same NVIDIA licence | ADE20K. Images: non-commercial research and education only (MIT does not own the copyright). Annotations BSD-3 | 15 MB fp32, 4 MB int8 (Xenova export) | Small. Attention with efficient reduction. Est. under 0.5 GB. Fit is fine, licence is the blocker | **Excluded** (code licence and image terms) |
| DeepLabV3 MobileNetV3-Large (torchvision) | BSD-3-Clause | No separate licence stated. Trained by torchvision. | A COCO subset with only the 20 Pascal VOC classes. COCO annotations CC BY 4.0; image terms follow Flickr (not fully confirmed) | about 43 MB (est. from 11M params) | Pure CNN, good tract fit. Est. under 0.5 GB | **Not useful.** The 20 VOC classes have no ground, grass or road class |

## Other models checked (all excluded)

| Model | Why excluded | Source |
|---|---|---|
| MiDaS v3.1 / v2.1 small | Code MIT. Training mix includes DIML (non-commercial), KITTI, NYU, 3D Movies and WSVD (film-frame data, no clear grant). Relative depth only | MiDaS README, DIML page |
| Metric3D v2 ViT-S (ONNX exists, 151 MB) | Code BSD-2. Training data includes Waymo, Cityscapes, DIML, Argoverse 2, Virtual KITTI (all research or NC terms). The `cc0` label on the ONNX re-export does not change the data terms | Metric3D README, paper |
| ZoeDepth | Code MIT. MiDaS BEiT-L backbone is too large. Metric heads trained on NYU and KITTI (KITTI is CC BY-NC-SA 3.0) | ZoeDepth README |
| Depth Anything 3 Small (Apache-2.0, 137 MB) | Training list includes ARKitScenes, ScanNet++ and vKitti2. Small is relative; the metric model (DA3 Metric Large, 350M) is too big | DA3 README, paper |
| DAv2 Metric-Hypersim-Small (Apache label, 99 MB ONNX) | Indoor model, max depth 20 m. Wrong domain. Backbone still inherits the DAv2 chain | DAv2 metric README |
| Mask2Former (all weights) | Model zoo says all weights are CC BY-NC 4.0 | Mask2Former MODEL_ZOO |
| OneFormer ADE20K (Swin-T) | MIT code and MIT label on the HF card, but ADE20K image terms are non-commercial. Deformable-attention style decoders are also a poor tract fit | HF card, ADE20K terms |
| Any Cityscapes model | Cityscapes is non-commercial | Cityscapes licence page |
| Known excluded by the owner | DUSt3R, MASt3R, UniDepth, Depth Pro | ADR 0064 |

## Candidate notes

### Depth Anything V2 Metric-Outdoor Small

- Code: Apache-2.0. https://raw.githubusercontent.com/DepthAnything/Depth-Anything-V2/main/LICENSE
- Repo statement: "Depth-Anything-V2-Small model is under the Apache-2.0 license. Depth-Anything-V2-Base/Large/Giant models are under the CC-BY-NC-4.0 license." https://github.com/DepthAnything/Depth-Anything-V2 (section LICENSE)
- Weights: the original card `depth-anything/Depth-Anything-V2-Metric-VKITTI-Small` has `license: apache-2.0`. https://huggingface.co/depth-anything/Depth-Anything-V2-Metric-VKITTI-Small
  The `-hf` card named in the spec has **no licence field**. https://huggingface.co/depth-anything/Depth-Anything-V2-Metric-Outdoor-Small-hf
- Training data: the card says the model is "fine-tuned ... for outdoor metric depth estimation using the synthetic Virtual KITTI datasets". Same URL as the `-hf` card.
- Virtual KITTI 2 terms, verified: "may be used for non-commercial purposes only and is subject to the Creative Commons Attribution-NonCommercial-ShareAlike 3.0". https://europe.naverlabs.com/research/computer-vision/proxy-virtual-worlds-vkitti-2/
- The Apache label sits on weights that are directly fine-tuned on an NC dataset. Whether the dataset terms bind the weights is a legal question. Under the owner's rule ("non-commercial anywhere in the chain") it is excluded.
- The backbone (DAv2 Small) also used VKITTI2 plus Hypersim (CC BY-SA 3.0, https://github.com/apple/ml-hypersim) in its 595K synthetic set. Source for the dataset list: https://arxiv.org/html/2406.09414
- ONNX evidence: the Metric-Outdoor model has no official ONNX. A community export of the Hypersim metric Small exists (`77ukhtar/depth-anything-v2-metric-onnx`, 99 MB, https://huggingface.co/77ukhtar/depth-anything-v2-metric-onnx). The relative Small has an Apache ONNX with int8 and fp16 variants. https://huggingface.co/onnx-community/depth-anything-v2-small
  fabio-sim/Depth-Anything-ONNX (Apache-2.0) exports Depth Anything with dynamic-shape support. https://github.com/fabio-sim/Depth-Anything-ONNX
- Size and speed (my estimates): 24.8M params, about 100 MB in fp32. At 518 x 518 a ViT-S with 1370 tokens plus the DPT head is a few tens of GMACs. Expect seconds per frame on a desktop CPU in tract. At 266 px it is about four times cheaper. Peak RAM 0.5-1.0 GB (weights 100 MB, per-layer attention maps about 45 MB, DPT head activations).

### MoGe-2 ViT-S

- Code: "MoGe code is released under the MIT license, except for DINOv2 code in `moge/model/modules/dinov2` which is released by Meta AI under the Apache 2.0 license." https://github.com/microsoft/MoGe (License section)
- Weights: `license: mit` on the model card, base model `facebook/dinov2-small`. https://huggingface.co/Ruicheng/moge-2-vits-normal
- Training data: 24 datasets, about 8.9M frames. The paper says "All datasets are publicly available for academic use". https://arxiv.org/html/2507.02546
  Real LiDAR sets include Argoverse2 and Waymo. SfM sets include ARKitScenes and ScanNet++. Synthetic sets include Hypersim, Synthia and TartanAir.
- Verified non-commercial item: Waymo Open Dataset "License Agreement for Non-Commercial Use" ("Non-commercial Purposes means research, teaching, scientific publication and personal experimentation"). https://waymo.com/open/terms/
  ARKitScenes uses an Apple licence that says "non-commercial purposes only" for the Apple software. The dataset terms were not retrievable in full. https://github.com/apple/ARKitScenes
  Argoverse 2, ScanNet++, Synthia, Taskonomy: terms not confirmed here. Treat as unknown or research-only.
- The MIT label on the weights does not remove the NC training-data terms. Excluded.
- ONNX evidence: official export `Ruicheng/moge-2-vits-normal-onnx`, 140.9 MB fp32, opset 14 or higher, dynamic input size and a variable token count. No model card and no licence field on the ONNX repo. https://huggingface.co/Ruicheng/moge-2-vits-normal-onnx and https://github.com/microsoft/MoGe/blob/main/docs/onnx.md
  The ONNX is the raw forward pass only. Focal and shift recovery must be reimplemented in Rust.
- Note: the paper describes only ViT-L and ViT-B ablations. The ViT-S weights exist in the repo table (35M params) but are not described in the paper.

### Depth Anything V2 Small (relative)

- Weights Apache-2.0: https://huggingface.co/depth-anything/Depth-Anything-V2-Small
- Training: BlendedMVS 115K, Hypersim 60K, IRS 103K, TartanAir 306K, VKITTI 2 20K (595K total). Pseudo-labelled real sets: BDD100K, Google Landmarks, ImageNet-21K, LSUN, Objects365, Open Images V7, Places365, SA-1B (62M total). Source: https://arxiv.org/html/2406.09414
- VKITTI2 is in the set, so it fails the rule. It also gives no metric scale, which the spec needs for the prior.

### SegFormer-B0 ADE20K

- Code licence: NVIDIA Source Code License. Section 3.3: "The Work and any derivative works thereof only may be used or intended for use non-commercially ... 'non-commercially' means for research or evaluation purposes only." https://raw.githubusercontent.com/NVlabs/SegFormer/master/LICENSE
- Weights: HF card `license: other`, which points to the same NVIDIA licence. https://huggingface.co/nvidia/segformer-b0-finetuned-ade-512-512
- Data: ADE20K terms. "Researcher shall use the Database only for non-commercial research and educational purposes." Software and annotations are BSD-3. https://groups.csail.mit.edu/vision/datasets/ADE20K/terms/
- ONNX: `Xenova/segformer-b0-finetuned-ade-512-512`, 15.3 MB fp32. https://huggingface.co/Xenova/segformer-b0-finetuned-ade-512-512
- Excluded on two counts.

### DeepLabV3 MobileNetV3-Large (torchvision)

- Code: BSD-3-Clause. https://github.com/pytorch/vision/blob/main/LICENSE
- Weights: "trained on a subset of COCO, using only the 20 categories that are present in the Pascal VOC dataset". https://github.com/pytorch/vision/blob/main/torchvision/models/segmentation/deeplabv3.py
- Data: COCO annotations are CC BY 4.0. Image terms follow Flickr; the COCO terms page could not be read in full here. https://cocodataset.org/#termsofuse and https://github.com/nightrome/cocostuff (Licensing section)
- Licence chain is the most permissive of all candidates, but the model cannot label ground. It is not useful for P0c.

## tract fit: what is known

- tract supports ONNX Resize including the cubic mode (PR 2108), which DINOv2 position embedding interpolation can use. https://github.com/sonos/tract/pull/2108
- tract has an active transformer track: attention detection and fusion (PRs 3641, 3438), BERT support (issue 331), LayerNorm. https://github.com/sonos/tract/issues/331
- I found **no public report** of tract running DINOv2, Depth Anything or MoGe. A GitHub issue search for "dinov2" in sonos/tract returned zero results. So tract fit for a ViT-S depth model is unproven. Any ship decision needs a spike: load the ONNX, check every op, time one frame.
- Dynamic shapes are the main risk. A fixed-size export (for example 518 x 518 or 266 x 266) is the safer path. The official MoGe-2 ONNX is dynamic.
- Fixed-size exports are available for Depth Anything. MoGe-2 would need its own fixed export.
- Burn's ONNX importer lists Depth-Anything-v2 as working, which shows the graph is expressible with common ops. https://github.com/tracel-ai/burn-onnx/issues/18 This is not evidence for tract.

## Recommendation

**No candidate passes cleanly. Recommend skipping H1 (P0c depth and segmentation helper).**

- Depth: Depth Anything V2 Metric-Outdoor Small is fine-tuned on Virtual KITTI 2 (CC BY-NC-SA 3.0). MoGe-2 ViT-S was trained on data that includes Waymo (non-commercial licence) and other research-only sets. Both fail the "NC anywhere in the chain" rule, even though their weights carry Apache-2.0 or MIT labels. Every other outdoor-capable option checked (DAv2 relative, MiDaS, Metric3D v2, ZoeDepth, DA3) has an NC or unclear dataset in its chain, or is too big.
- Ground segmentation: SegFormer-B0 has an NVIDIA non-commercial code licence and ADE20K image terms are non-commercial. Mask2Former weights are CC BY-NC 4.0. Cityscapes is non-commercial. The only permissive-looking model (torchvision DeepLabV3) has no ground class. Use the **"tracks-only ground" fallback** from spec O6.
- O1 answer: neither DAv2 Metric-Outdoor-S nor MoGe-2 ViT-S passes the licence check. Per the spec default, "else no P0c".
- If the owner wants to accept a legal reading that weights are not bound by the training-data licence, the least bad option is DAv2 Metric-Outdoor Small (Apache-2.0 weights label, smallest, 99 MB). That needs an explicit owner decision after the lawyer role reviews it, plus a tract spike. It is not recommended by default.
- Revisit if a depth model appears whose full data list is only CC BY / CC0 / permissive synthetic sets (for example TartanAir, BlendedMVS), with a permissive weights licence and a published data card.

### What Part A showed (ADR-0067)

Part A did not meet the yaw and position targets, but a depth model would not close that gap.
The map_eval synthetic yard reaches position 8.1 m mean and yaw 37° even with the look and
motion cues. With true pairs and true hand-offs it reaches 7.6 m and 29°. The remaining error is
the turn of the route between two cameras that do not overlap. Walkers turn where nobody sees
them, so a hand-off fixes where the next camera stands but not which way it faces. Depth and
ground segmentation work inside one camera's view. They cannot see a turn that happens between
two views. So skip H1 on the licence check and on the evidence. The yaw across a blind gap needs
another source: the owner's heading for that camera (already in the editor), a landmark both
cameras see, or a compass reading.

## Source list (all pages read on 2026-12-09)

- https://github.com/DepthAnything/Depth-Anything-V2
- https://huggingface.co/depth-anything/Depth-Anything-V2-Metric-Outdoor-Small-hf
- https://huggingface.co/depth-anything/Depth-Anything-V2-Metric-VKITTI-Small
- https://huggingface.co/depth-anything/Depth-Anything-V2-Small
- https://arxiv.org/html/2406.09414
- https://europe.naverlabs.com/research/computer-vision/proxy-virtual-worlds-vkitti-2/
- https://github.com/apple/ml-hypersim
- https://github.com/microsoft/MoGe and https://huggingface.co/Ruicheng/moge-2-vits-normal
- https://arxiv.org/html/2507.02546
- https://waymo.com/open/terms/
- https://github.com/isl-org/MiDaS and https://dimlrgbd.github.io/
- https://github.com/YvanYin/Metric3D and https://arxiv.org/html/2404.15506
- https://github.com/ByteDance-Seed/Depth-Anything-3 and https://arxiv.org/html/2511.10647
- https://github.com/NVlabs/SegFormer and https://huggingface.co/nvidia/segformer-b0-finetuned-ade-512-512
- https://groups.csail.mit.edu/vision/datasets/ADE20K/terms/
- https://github.com/facebookresearch/Mask2Former/blob/main/MODEL_ZOO.md
- https://www.cityscapes-dataset.com/license/
- https://github.com/pytorch/vision and https://github.com/nightrome/cocostuff
- https://github.com/sonos/tract (PR 2108, issue 331)
