#!/usr/bin/env swift
import Foundation
import Vision
import AppKit

guard CommandLine.arguments.count >= 2 else {
    fputs("Usage: detect_face.swift <image_path>\n", stderr)
    exit(1)
}

let path = CommandLine.arguments[1]
guard let nsImage = NSImage(contentsOfFile: path),
      let cgImage = nsImage.cgImage(forProposedRect: nil, context: nil, hints: nil) else {
    fputs("Failed to load image: \(path)\n", stderr)
    exit(1)
}

let width = Double(cgImage.width)
let height = Double(cgImage.height)

let req = VNDetectFaceLandmarksRequest()
let handler = VNImageRequestHandler(cgImage: cgImage, options: [:])
do {
    try handler.perform([req])
} catch {
    fputs("Vision failed: \(error)\n", stderr)
    exit(1)
}

guard let faces = req.results,
      let face = faces.max(by: { $0.boundingBox.width * $0.boundingBox.height < $1.boundingBox.width * $1.boundingBox.height }),
      let landmarks = face.landmarks else {
    print("{\"found\":false,\"width\":\(Int(width)),\"height\":\(Int(height))}")
    exit(0)
}

let bb = face.boundingBox
func pts(_ region: VNFaceLandmarkRegion2D?) -> [[Double]] {
    guard let r = region else { return [] }
    return r.normalizedPoints.map { p in
        let x = (bb.origin.x + Double(p.x) * bb.size.width) * width
        let y = (1.0 - (bb.origin.y + Double(p.y) * bb.size.height)) * height
        return [round(x * 100) / 100, round(y * 100) / 100]
    }
}

let payload: [String: Any] = [
    "found": true,
    "width": Int(width),
    "height": Int(height),
    "bbox": [
        round(bb.origin.x * width * 100) / 100,
        round((1.0 - bb.origin.y - bb.size.height) * height * 100) / 100,
        round(bb.size.width * width * 100) / 100,
        round(bb.size.height * height * 100) / 100
    ],
    "leftEye": pts(landmarks.leftEye),
    "rightEye": pts(landmarks.rightEye),
    "leftPupil": pts(landmarks.leftPupil),
    "rightPupil": pts(landmarks.rightPupil),
    "leftEyebrow": pts(landmarks.leftEyebrow),
    "rightEyebrow": pts(landmarks.rightEyebrow),
    "nose": pts(landmarks.nose),
    "outerLips": pts(landmarks.outerLips),
    "innerLips": pts(landmarks.innerLips),
    "faceContour": pts(landmarks.faceContour)
]

let data = try JSONSerialization.data(withJSONObject: payload, options: [.prettyPrinted])
print(String(data: data, encoding: .utf8)!)
