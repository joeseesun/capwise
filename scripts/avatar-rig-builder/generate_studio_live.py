#!/usr/bin/env python3
"""Generates the original 26-part 'Studio Live' (Mina) Cap Rig v1 character pack."""

from __future__ import annotations

import json
import subprocess
import sys
import tempfile
from pathlib import Path
from PIL import Image

W = 1024
H = 1024

SHARED_DEFS = """
<defs>
  <linearGradient id="hairMain" x1="0.2" y1="0" x2="0.8" y2="1">
    <stop offset="0%" stop-color="#353D63"/>
    <stop offset="52%" stop-color="#232842"/>
    <stop offset="100%" stop-color="#171A2E"/>
  </linearGradient>
  <linearGradient id="hairDeep" x1="0.5" y1="0" x2="0.5" y2="1">
    <stop offset="0%" stop-color="#1F243D"/>
    <stop offset="65%" stop-color="#16192C"/>
    <stop offset="100%" stop-color="#111322"/>
  </linearGradient>
  <linearGradient id="hairHighlight" x1="0" y1="0" x2="1" y2="0.2">
    <stop offset="0%" stop-color="#9EB5FF" stop-opacity="0"/>
    <stop offset="30%" stop-color="#B5C8FF" stop-opacity="0.45"/>
    <stop offset="50%" stop-color="#E2ECFF" stop-opacity="0.65"/>
    <stop offset="70%" stop-color="#B5C8FF" stop-opacity="0.45"/>
    <stop offset="100%" stop-color="#9EB5FF" stop-opacity="0"/>
  </linearGradient>
  <linearGradient id="skinBase" x1="0.5" y1="0" x2="0.5" y2="1">
    <stop offset="0%" stop-color="#FFF0E6"/>
    <stop offset="62%" stop-color="#FDE2D2"/>
    <stop offset="100%" stop-color="#F6CEBE"/>
  </linearGradient>
  <linearGradient id="skinShadow" x1="0.5" y1="0" x2="0.5" y2="1">
    <stop offset="0%" stop-color="#E7B3A2" stop-opacity="0.72"/>
    <stop offset="100%" stop-color="#F6CEBE" stop-opacity="0"/>
  </linearGradient>
  <radialGradient id="blushGrad" cx="0.5" cy="0.5" r="0.5">
    <stop offset="0%" stop-color="#F58692" stop-opacity="0.62"/>
    <stop offset="65%" stop-color="#F7A1A9" stop-opacity="0.24"/>
    <stop offset="100%" stop-color="#F7A1A9" stop-opacity="0"/>
  </radialGradient>
  <linearGradient id="scleraGrad" x1="0.5" y1="0" x2="0.5" y2="1">
    <stop offset="0%" stop-color="#C8CBE0"/>
    <stop offset="28%" stop-color="#F2F3F9"/>
    <stop offset="100%" stop-color="#FFFFFF"/>
  </linearGradient>
  <linearGradient id="irisGrad" x1="0.5" y1="0" x2="0.5" y2="1">
    <stop offset="0%" stop-color="#192342"/>
    <stop offset="34%" stop-color="#27507F"/>
    <stop offset="68%" stop-color="#3F9CB8"/>
    <stop offset="92%" stop-color="#89E2DD"/>
    <stop offset="100%" stop-color="#F5C992"/>
  </linearGradient>
  <radialGradient id="irisGlow" cx="0.5" cy="0.76" r="0.46">
    <stop offset="0%" stop-color="#BFF9F2" stop-opacity="0.9"/>
    <stop offset="55%" stop-color="#5FD3D4" stop-opacity="0.38"/>
    <stop offset="100%" stop-color="#27507F" stop-opacity="0"/>
  </radialGradient>
  <linearGradient id="jacketGrad" x1="0.2" y1="0" x2="0.8" y2="1">
    <stop offset="0%" stop-color="#38405A"/>
    <stop offset="55%" stop-color="#292F45"/>
    <stop offset="100%" stop-color="#1D2234"/>
  </linearGradient>
  <linearGradient id="shirtGrad" x1="0.5" y1="0" x2="0.5" y2="1">
    <stop offset="0%" stop-color="#FFFFFF"/>
    <stop offset="100%" stop-color="#EAE5DE"/>
  </linearGradient>
  <linearGradient id="headphoneShell" x1="0.2" y1="0" x2="0.8" y2="1">
    <stop offset="0%" stop-color="#485270"/>
    <stop offset="55%" stop-color="#282E42"/>
    <stop offset="100%" stop-color="#1A1E2D"/>
  </linearGradient>
  <linearGradient id="cavityGrad" x1="0.5" y1="0" x2="0.5" y2="1">
    <stop offset="0%" stop-color="#4B1B2A"/>
    <stop offset="55%" stop-color="#762D42"/>
    <stop offset="100%" stop-color="#9A4259"/>
  </linearGradient>
  <linearGradient id="tongueGrad" x1="0.5" y1="0" x2="0.5" y2="1">
    <stop offset="0%" stop-color="#F198A4"/>
    <stop offset="100%" stop-color="#D76779"/>
  </linearGradient>
</defs>
"""


def wrap_svg(body: str) -> str:
    return (
        f'<svg xmlns="http://www.w3.org/2000/svg" width="{W}" height="{H}" '
        f'viewBox="0 0 {W} {H}">{SHARED_DEFS}{body}</svg>\n'
    )


def build_layers() -> dict[str, str]:
    layers: dict[str, str] = {}

    layers["back_hair"] = wrap_svg("""
      <path d="M 326 248 C 254 294 218 416 214 576 C 212 678 232 768 274 824
               C 304 794 316 746 322 698 C 340 762 378 812 426 838
               C 454 810 478 784 512 786 C 546 784 570 810 598 838
               C 646 812 684 762 702 698 C 708 746 720 794 750 824
               C 792 768 812 678 810 576 C 806 416 770 294 698 248
               C 646 140 582 108 512 108 C 442 108 378 140 326 248 Z"
            fill="url(#hairDeep)" stroke="#121423" stroke-width="5" stroke-linejoin="round"/>
      <path d="M 272 478 C 256 594 268 708 308 776 C 292 702 288 594 304 494 Z"
            fill="#323A5E" opacity="0.52"/>
      <path d="M 752 478 C 768 594 756 708 716 776 C 732 702 736 594 720 494 Z"
            fill="#323A5E" opacity="0.52"/>
      <path d="M 244 410 C 216 488 214 584 226 672" fill="none" stroke="#6E84C2" stroke-width="4" stroke-linecap="round" opacity="0.28"/>
      <path d="M 780 410 C 808 488 810 584 798 672" fill="none" stroke="#6E84C2" stroke-width="4" stroke-linecap="round" opacity="0.28"/>
    """)

    layers["torso"] = wrap_svg("""
      <path d="M 418 678 C 330 694 268 742 238 824 L 204 1018 L 820 1018 L 786 824
               C 756 742 694 694 606 678 L 574 662 L 450 662 Z"
            fill="url(#jacketGrad)" stroke="#181C2B" stroke-width="5" stroke-linejoin="round"/>
      <path d="M 454 574 L 570 574 L 574 692 L 450 692 Z" fill="url(#skinBase)" stroke="#C69586" stroke-width="3"/>
      <path d="M 442 664 C 464 736 488 796 512 830 C 536 796 560 736 582 664
               C 554 676 470 676 442 664 Z"
            fill="url(#shirtGrad)" stroke="#D0C7BC" stroke-width="3"/>
      <path d="M 432 658 L 386 702 L 434 752 L 414 780 L 512 848 L 448 666 Z"
            fill="#404968" stroke="#1C2032" stroke-width="4" stroke-linejoin="round"/>
      <path d="M 592 658 L 638 702 L 590 752 L 610 780 L 512 848 L 576 666 Z"
            fill="#404968" stroke="#1C2032" stroke-width="4" stroke-linejoin="round"/>
      <path d="M 512 844 L 512 1018" stroke="#1A1E2D" stroke-width="5"/>
      <rect x="498" y="858" width="28" height="12" rx="6" fill="#53DDD4" stroke="#1F2538" stroke-width="3"/>
      <path d="M 452 650 C 482 656 542 656 572 650 L 578 692 C 546 708 478 708 446 692 Z"
            fill="#F8F5F0" stroke="#C9BFB4" stroke-width="3"/>
      <path d="M 294 824 C 282 886 276 952 272 1018" fill="none" stroke="#181C2B" stroke-width="5" stroke-linecap="round"/>
      <path d="M 730 824 C 742 886 748 952 752 1018" fill="none" stroke="#181C2B" stroke-width="5" stroke-linecap="round"/>
      <circle cx="428" cy="792" r="9" fill="#53DDD4" stroke="#1E2336" stroke-width="3"/>
      <circle cx="428" cy="792" r="3.5" fill="#E8FFFD"/>
    """)

    layers["neck_shadow"] = wrap_svg("""
      <path d="M 454 584 C 488 616 536 616 570 584 L 572 648
               C 538 666 486 666 452 648 Z"
            fill="url(#skinShadow)"/>
    """)

    layers["ear_l"] = wrap_svg("""
      <path d="M 342 426 C 314 422 302 454 310 486 C 316 510 334 524 352 518 Z"
            fill="url(#skinBase)" stroke="#C69586" stroke-width="4" stroke-linejoin="round"/>
      <path d="M 332 452 C 322 460 322 480 334 492" fill="none" stroke="#D9A798" stroke-width="4" stroke-linecap="round"/>
    """)

    layers["ear_r"] = wrap_svg("""
      <path d="M 682 426 C 710 422 722 454 714 486 C 708 510 690 524 672 518 Z"
            fill="url(#skinBase)" stroke="#C69586" stroke-width="4" stroke-linejoin="round"/>
      <path d="M 692 452 C 702 460 702 480 690 492" fill="none" stroke="#D9A798" stroke-width="4" stroke-linecap="round"/>
    """)

    layers["face_base"] = wrap_svg("""
      <path d="M 342 356 C 340 246 410 184 512 184 C 614 184 684 246 682 356
               C 682 446 672 512 630 562 C 594 602 548 622 512 624
               C 476 622 430 602 394 562 C 352 512 342 446 342 356 Z"
            fill="url(#skinBase)" stroke="#BD8D7E" stroke-width="4.5" stroke-linejoin="round"/>
      <path d="M 356 462 C 378 548 446 610 512 618 C 578 610 646 548 668 462
               C 644 532 580 594 512 602 C 444 594 380 532 356 462 Z"
            fill="#F1BEAE" opacity="0.45"/>
    """)

    layers["blush"] = wrap_svg("""
      <ellipse cx="394" cy="488" rx="46" ry="22" fill="url(#blushGrad)"/>
      <ellipse cx="630" cy="488" rx="46" ry="22" fill="url(#blushGrad)"/>
      <path d="M 378 488 L 386 481 M 392 490 L 400 483 M 406 490 L 414 483"
            stroke="#EE7B8A" stroke-width="2.6" stroke-linecap="round" opacity="0.45"/>
      <path d="M 610 490 L 618 483 M 624 490 L 632 483 M 638 488 L 646 481"
            stroke="#EE7B8A" stroke-width="2.6" stroke-linecap="round" opacity="0.45"/>
    """)

    layers["nose"] = wrap_svg("""
      <path d="M 510 462 L 506 476 C 508 480 514 480 518 477"
            fill="none" stroke="#C58F80" stroke-width="3.6" stroke-linecap="round" stroke-linejoin="round"/>
      <ellipse cx="514" cy="472" rx="4.5" ry="3" fill="#FFF7F2" opacity="0.72"/>
    """)

    for side, cx, flip in [("l", 422, 1), ("r", 602, -1)]:
        # Sclera (hardware stencil mask)
        layers[f"eye_{side}_sclera"] = wrap_svg(f"""
          <path d="M {cx - 52 * flip} 428
                   C {cx - 38 * flip} 388 {cx + 24 * flip} 384 {cx + 48 * flip} 418
                   C {cx + 52 * flip} 448 {cx + 30 * flip} 472 {cx - 4 * flip} 472
                   C {cx - 36 * flip} 472 {cx - 54 * flip} 452 {cx - 52 * flip} 428 Z"
                fill="url(#scleraGrad)"/>
        """)

        # Iris
        layers[f"eye_{side}_iris"] = wrap_svg(f"""
          <ellipse cx="{cx + 2 * flip}" cy="432" rx="33" ry="37" fill="url(#irisGrad)" stroke="#18203B" stroke-width="3.2"/>
          <ellipse cx="{cx + 2 * flip}" cy="432" rx="30" ry="34" fill="url(#irisGlow)"/>
          <ellipse cx="{cx + 2 * flip}" cy="431" rx="14.5" ry="17" fill="#151B32"/>
          <path d="M {cx - 18 * flip} 454 C {cx - 6 * flip} 464 {cx + 12 * flip} 464 {cx + 22 * flip} 454"
                fill="none" stroke="#C9FFF7" stroke-width="4.5" stroke-linecap="round" opacity="0.88"/>
        """)

        # Main highlight (jelly physics)
        layers[f"eye_{side}_highlight_main"] = wrap_svg(f"""
          <ellipse cx="{cx - 12 * flip}" cy="414" rx="11.5" ry="9"
                   transform="rotate({-18 * flip} {cx - 12 * flip} 414)"
                   fill="#FFFFFF" opacity="0.96"/>
        """)

        # Sub highlight + starry twinkle (jelly physics)
        layers[f"eye_{side}_highlight_sub"] = wrap_svg(f"""
          <circle cx="{cx + 16 * flip}" cy="449" r="5.5" fill="#E3FFFC" opacity="0.92"/>
          <path d="M {cx + 14 * flip} 417 L {cx + 16 * flip} 423 L {cx + 22 * flip} 425
                   L {cx + 16 * flip} 427 L {cx + 14 * flip} 433 L {cx + 12 * flip} 427
                   L {cx + 6 * flip} 425 L {cx + 12 * flip} 423 Z"
                fill="#FFFFFF" opacity="0.85"/>
        """)

        # Upper lashes + delicate eyelid crease
        layers[f"eye_{side}_lashes_upper"] = wrap_svg(f"""
          <path d="M {cx - 60 * flip} 428
                   C {cx - 42 * flip} 382 {cx + 24 * flip} 376 {cx + 52 * flip} 412
                   C {cx + 30 * flip} 392 {cx - 32 * flip} 396 {cx - 52 * flip} 432 Z"
                fill="#1D1E2E"/>
          <path d="M {cx - 56 * flip} 426 L {cx - 65 * flip} 418 M {cx - 48 * flip} 410 L {cx - 56 * flip} 400"
                stroke="#1D1E2E" stroke-width="4.2" stroke-linecap="round"/>
          <path d="M {cx - 42 * flip} 384 C {cx - 16 * flip} 370 {cx + 22 * flip} 372 {cx + 42 * flip} 389"
                fill="none" stroke="#A6786E" stroke-width="3" stroke-linecap="round" opacity="0.85"/>
        """)

        # Lower lashes
        layers[f"eye_{side}_lashes_lower"] = wrap_svg(f"""
          <path d="M {cx - 34 * flip} 470 C {cx - 6 * flip} 476 {cx + 22 * flip} 474 {cx + 38 * flip} 464"
                fill="none" stroke="#5E464D" stroke-width="3.2" stroke-linecap="round" opacity="0.72"/>
        """)

        # Closed eye smiling arc
        layers[f"eye_{side}_closed"] = wrap_svg(f"""
          <path d="M {cx - 52 * flip} 438
                   C {cx - 28 * flip} 414 {cx + 22 * flip} 414 {cx + 46 * flip} 436"
                fill="none" stroke="#1E1F30" stroke-width="7.5" stroke-linecap="round"/>
          <path d="M {cx - 48 * flip} 435 L {cx - 58 * flip} 428"
                stroke="#1E1F30" stroke-width="4.5" stroke-linecap="round"/>
        """)

        # Eyebrow
        layers[f"brow_{side}"] = wrap_svg(f"""
          <path d="M {cx - 48 * flip} 364
                   C {cx - 18 * flip} 351 {cx + 20 * flip} 352 {cx + 44 * flip} 364"
                fill="none" stroke="#2D3354" stroke-width="7.5" stroke-linecap="round"/>
        """)

    # Mouth (5 layers)
    layers["mouth_cavity"] = wrap_svg("""
      <path d="M 464 522 C 482 515 542 515 560 522
               C 558 552 542 572 512 574 C 482 572 466 552 464 522 Z"
            fill="url(#cavityGrad)"/>
    """)

    layers["mouth_tongue"] = wrap_svg("""
      <path d="M 476 556 C 488 542 536 542 548 556
               C 542 572 528 576 512 576 C 496 576 482 572 476 556 Z"
            fill="url(#tongueGrad)"/>
      <ellipse cx="512" cy="556" rx="18" ry="6" fill="#F9BAC3" opacity="0.55"/>
    """)

    layers["mouth_teeth"] = wrap_svg("""
      <path d="M 470 520 C 488 516 536 516 554 520 L 550 532
               C 532 535 492 535 474 532 Z"
            fill="#FFFDF9"/>
    """)

    layers["mouth_lip_open"] = wrap_svg("""
      <path d="M 462 522 C 482 515 542 515 562 522"
            fill="none" stroke="#7A3844" stroke-width="4.6" stroke-linecap="round"/>
      <path d="M 466 526 C 470 554 486 573 512 575 C 538 573 554 554 558 526"
            fill="none" stroke="#8C4855" stroke-width="3.4" stroke-linecap="round"/>
      <ellipse cx="512" cy="581" rx="14" ry="3.5" fill="#FFF2EB" opacity="0.72"/>
    """)

    layers["mouth_closed"] = wrap_svg("""
      <path d="M 468 532 C 488 542 536 542 556 532"
            fill="none" stroke="#7E3D48" stroke-width="4.6" stroke-linecap="round"/>
      <path d="M 498 546 C 506 549 518 549 526 546"
            fill="none" stroke="#D8A399" stroke-width="3" stroke-linecap="round" opacity="0.65"/>
    """)

    # Side hair locks (left & right — 2-segment pendulum physics)
    layers["hair_side_l"] = wrap_svg("""
      <path d="M 378 214 C 324 260 286 356 286 474 C 286 566 302 648 342 712
               C 350 650 350 578 354 510 C 362 556 376 594 396 626
               C 386 554 374 476 372 396 C 370 330 384 268 408 224 Z"
            fill="url(#hairMain)" stroke="#131627" stroke-width="4.5" stroke-linejoin="round"/>
      <path d="M 326 362 C 316 450 318 546 336 638"
            fill="none" stroke="#89A4E8" stroke-width="4.5" stroke-linecap="round" opacity="0.32"/>
    """)

    layers["hair_side_r"] = wrap_svg("""
      <path d="M 646 214 C 700 260 738 356 738 474 C 738 566 722 648 682 712
               C 674 650 674 578 670 510 C 662 556 648 594 628 626
               C 638 554 650 476 652 396 C 654 330 640 268 616 224 Z"
            fill="url(#hairMain)" stroke="#131627" stroke-width="4.5" stroke-linejoin="round"/>
      <path d="M 698 362 C 708 450 706 546 688 638"
            fill="none" stroke="#89A4E8" stroke-width="4.5" stroke-linecap="round" opacity="0.32"/>
    """)

    # Front bangs + anime hair halo highlight
    layers["hair_bangs"] = wrap_svg("""
      <path d="M 332 342 C 330 226 404 142 512 142 C 620 142 694 226 692 342
               C 678 310 662 288 648 274 C 650 316 644 358 626 392
               C 614 356 604 318 594 286 C 584 342 564 388 538 414
               C 534 374 526 332 516 296 C 506 346 488 388 462 412
               C 456 370 448 326 440 290 C 424 334 404 368 382 390
               C 374 354 370 316 372 280 C 358 296 344 318 332 342 Z"
            fill="url(#hairMain)" stroke="#131627" stroke-width="4.5" stroke-linejoin="round"/>
      <path d="M 374 260 C 398 242 422 248 446 258 C 468 246 490 250 512 256
               C 534 250 556 246 578 258 C 602 248 626 242 650 260
               C 626 270 604 262 580 272 C 558 262 536 266 512 272
               C 488 266 466 262 444 272 C 420 262 398 270 374 260 Z"
            fill="url(#hairHighlight)"/>
    """)

    # Springy ahoge at crown (anchorTop = false)
    layers["ahoge"] = wrap_svg("""
      <path d="M 508 156 C 488 106 516 58 576 62 C 542 82 532 108 538 148
               C 530 156 516 158 508 156 Z"
            fill="url(#hairMain)" stroke="#131627" stroke-width="4.2" stroke-linejoin="round"/>
      <path d="M 518 112 C 524 90 540 76 558 72" fill="none" stroke="#A6BDFF" stroke-width="3.2" stroke-linecap="round" opacity="0.55"/>
    """)

    # Sleek studio headphones (head-mounted designer accessory with subtle teal LED ring)
    layers["headphones"] = wrap_svg("""
      <path d="M 294 378 C 296 206 388 114 512 114 C 636 114 728 206 730 378"
            fill="none" stroke="#22273B" stroke-width="26" stroke-linecap="round"/>
      <path d="M 304 368 C 308 214 394 126 512 126 C 630 126 716 214 720 368"
            fill="none" stroke="#4D587A" stroke-width="7" stroke-linecap="round" opacity="0.72"/>
      <rect x="266" y="366" width="54" height="128" rx="26" fill="url(#headphoneShell)" stroke="#141826" stroke-width="4.5"/>
      <rect x="280" y="390" width="18" height="80" rx="9" fill="none" stroke="#53DDD4" stroke-width="4.5"/>
      <rect x="704" y="366" width="54" height="128" rx="26" fill="url(#headphoneShell)" stroke="#141826" stroke-width="4.5"/>
      <rect x="726" y="390" width="18" height="80" rx="9" fill="none" stroke="#53DDD4" stroke-width="4.5"/>
    """)

    return layers


def build_recipe() -> dict:
    return {
        "id": "studio-live",
        "name": "Mina (2.5D)",
        "nameZh": "星语 2.5D",
        "canvas": {"width": W, "height": H},
        "pivots": {
            "neck": [0.5, 0.625],
            "head": [0.5, 0.455],
            "eyeL": [0.412, 0.422],
            "eyeR": [0.588, 0.422],
            "mouth": [0.5, 0.532],
        },
        "framing": {
            "bubble": [0.16, 0.04, 0.68, 0.68],
            "split": [0.05, 0.02, 0.90, 0.96],
        },
        "backdrop": [243, 239, 233, 255],
        "physics": [
            {"id": "body", "segments": 1, "stiffness": 16.0, "damping": 5.5, "gain": 0.45, "gravity": 0.15, "driver": "voice"},
            {"id": "hair_back", "segments": 2, "stiffness": 20.0, "damping": 4.8, "gain": 1.15, "gravity": 0.45, "driver": "head"},
            {"id": "hair_side_l", "segments": 2, "stiffness": 24.0, "damping": 5.0, "gain": 1.05, "gravity": 0.40, "driver": "head"},
            {"id": "hair_side_r", "segments": 2, "stiffness": 24.0, "damping": 5.0, "gain": 1.05, "gravity": 0.40, "driver": "head"},
            {"id": "hair_bangs", "segments": 1, "stiffness": 34.0, "damping": 6.4, "gain": 0.55, "gravity": 0.18, "driver": "head"},
            {"id": "ahoge", "segments": 2, "stiffness": 32.0, "damping": 3.8, "gain": 1.45, "gravity": 0.30, "driver": "head"},
            {"id": "eye_jelly", "segments": 1, "stiffness": 44.0, "damping": 6.0, "gain": 0.95, "gravity": 0.0, "driver": "gaze"},
        ],
        "parts": [
            {"id": "back_hair", "role": "backHair", "zIndex": 0, "mesh": [12, 12], "parallax": [-0.32, -0.18], "physicsChain": "hair_back"},
            {"id": "torso", "role": "torso", "zIndex": 2, "mesh": [10, 12], "parallax": [0.0, 0.0], "headAttached": False},
            {"id": "neck_shadow", "role": "neckShadow", "zIndex": 3, "mesh": [6, 6], "parallax": [0.0, 0.0], "headAttached": False},
            {"id": "ear_l", "role": "earL", "zIndex": 4, "mesh": [4, 4], "parallax": [-0.42, -0.12]},
            {"id": "ear_r", "role": "earR", "zIndex": 5, "mesh": [4, 4], "parallax": [-0.42, -0.12]},
            {"id": "face_base", "role": "faceBase", "zIndex": 6, "mesh": [12, 12], "parallax": [0.10, 0.08]},
            {"id": "blush", "role": "blush", "zIndex": 7, "mesh": [6, 4], "parallax": [0.68, 0.52]},
            {"id": "eye_l_sclera", "role": "eyeScleraL", "zIndex": 10, "mesh": [8, 8], "parallax": [0.46, 0.34]},
            {"id": "eye_l_iris", "role": "eyeIrisL", "zIndex": 11, "mesh": [6, 6], "parallax": [0.52, 0.38], "clipBy": "eye_l_sclera"},
            {"id": "eye_l_highlight_main", "role": "eyeHighlightMainL", "zIndex": 12, "mesh": [4, 4], "parallax": [0.58, 0.42], "clipBy": "eye_l_sclera", "physicsChain": "eye_jelly"},
            {"id": "eye_l_highlight_sub", "role": "eyeHighlightSubL", "zIndex": 13, "mesh": [4, 4], "parallax": [0.58, 0.42], "clipBy": "eye_l_sclera", "physicsChain": "eye_jelly"},
            {"id": "eye_l_lashes_lower", "role": "eyeLashesLowerL", "zIndex": 14, "mesh": [6, 4], "parallax": [0.52, 0.38]},
            {"id": "eye_l_lashes_upper", "role": "eyeLashesUpperL", "zIndex": 15, "mesh": [8, 4], "parallax": [0.55, 0.40], "overBangsAlpha": 0.24},
            {"id": "eye_l_closed", "role": "eyeClosedL", "zIndex": 16, "mesh": [8, 4], "parallax": [0.55, 0.40]},
            {"id": "eye_r_sclera", "role": "eyeScleraR", "zIndex": 20, "mesh": [8, 8], "parallax": [0.46, 0.34]},
            {"id": "eye_r_iris", "role": "eyeIrisR", "zIndex": 21, "mesh": [6, 6], "parallax": [0.52, 0.38], "clipBy": "eye_r_sclera"},
            {"id": "eye_r_highlight_main", "role": "eyeHighlightMainR", "zIndex": 22, "mesh": [4, 4], "parallax": [0.58, 0.42], "clipBy": "eye_r_sclera", "physicsChain": "eye_jelly"},
            {"id": "eye_r_highlight_sub", "role": "eyeHighlightSubR", "zIndex": 23, "mesh": [4, 4], "parallax": [0.58, 0.42], "clipBy": "eye_r_sclera", "physicsChain": "eye_jelly"},
            {"id": "eye_r_lashes_lower", "role": "eyeLashesLowerR", "zIndex": 24, "mesh": [6, 4], "parallax": [0.52, 0.38]},
            {"id": "eye_r_lashes_upper", "role": "eyeLashesUpperR", "zIndex": 25, "mesh": [8, 4], "parallax": [0.55, 0.40], "overBangsAlpha": 0.24},
            {"id": "eye_r_closed", "role": "eyeClosedR", "zIndex": 26, "mesh": [8, 4], "parallax": [0.55, 0.40]},
            {"id": "nose", "role": "nose", "zIndex": 28, "mesh": [4, 4], "parallax": [1.24, 0.85]},
            {"id": "mouth_cavity", "role": "mouthCavity", "zIndex": 30, "mesh": [8, 8], "parallax": [0.82, 0.65]},
            {"id": "mouth_tongue", "role": "mouthTongue", "zIndex": 31, "mesh": [6, 6], "parallax": [0.84, 0.65], "clipBy": "mouth_cavity"},
            {"id": "mouth_teeth", "role": "mouthTeeth", "zIndex": 32, "mesh": [6, 4], "parallax": [0.85, 0.65], "clipBy": "mouth_cavity"},
            {"id": "mouth_lip_open", "role": "mouthLipOpen", "zIndex": 33, "mesh": [8, 6], "parallax": [0.86, 0.65]},
            {"id": "mouth_closed", "role": "mouthClosed", "zIndex": 34, "mesh": [8, 4], "parallax": [0.86, 0.65]},
            {"id": "brow_l", "role": "browL", "zIndex": 36, "mesh": [6, 4], "parallax": [0.62, 0.45], "overBangsAlpha": 0.56},
            {"id": "brow_r", "role": "browR", "zIndex": 37, "mesh": [6, 4], "parallax": [0.62, 0.45], "overBangsAlpha": 0.56},
            {"id": "hair_side_l", "role": "hairSideL", "zIndex": 40, "mesh": [8, 12], "parallax": [0.35, 0.22], "physicsChain": "hair_side_l"},
            {"id": "hair_side_r", "role": "hairSideR", "zIndex": 41, "mesh": [8, 12], "parallax": [0.35, 0.22], "physicsChain": "hair_side_r"},
            {"id": "hair_bangs", "role": "hairBangs", "zIndex": 42, "mesh": [10, 8], "parallax": [0.74, 0.48], "physicsChain": "hair_bangs"},
            {"id": "headphones", "role": "accessory", "zIndex": 44, "mesh": [8, 8], "parallax": [-0.14, 0.05]},
            {"id": "ahoge", "role": "ahoge", "zIndex": 45, "mesh": [6, 8], "parallax": [0.22, 0.16], "physicsChain": "ahoge", "anchorTop": False},
        ],
    }


def main() -> None:
    repo_root = Path(__file__).resolve().parents[2]
    out_dir = repo_root / "crates/recording/src/avatar/art/studio_live"
    builder = Path(__file__).resolve().parent / "build_rig.py"

    with tempfile.TemporaryDirectory() as tmp:
        tmp_dir = Path(tmp)
        for pid, svg in build_layers().items():
            (tmp_dir / f"{pid}.svg").write_text(svg, encoding="utf-8")
        recipe_path = tmp_dir / "recipe.json"
        recipe_path.write_text(json.dumps(build_recipe(), indent=2), encoding="utf-8")
        subprocess.run(
            [
                sys.executable,
                str(builder),
                "--recipe",
                str(recipe_path),
                "--input-dir",
                str(tmp_dir),
                "--out",
                str(out_dir),
                "--matte",
                "none",
                "--pad",
                "4",
            ],
            check=True,
        )


if __name__ == "__main__":
    main()
