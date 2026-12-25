import { readFile } from "node:fs/promises";
import { fileURLToPath } from "node:url";

const DEFAULT_MANIFEST_URL =
	"https://github.com/joeseesun/capwise/releases/latest/download/latest.json";
const R2_BASE_URL = "https://capwise-updates.qiaomu.ai/channels/stable";
const REQUIRED_PLATFORMS = [
	"darwin-aarch64",
	"darwin-x86_64",
	"windows-x86_64",
	"linux-x86_64-deb",
];
const PUBLIC_KEY_PATH = fileURLToPath(
	new URL("../packaging/updater.pub", import.meta.url),
);

function parseArgs(argv) {
	let target = DEFAULT_MANIFEST_URL;
	let expectedVersion = null;
	let skipNetwork = false;
	let r2 = false;
	for (let i = 0; i < argv.length; i += 1) {
		const arg = argv[i];
		if (arg === "--expected-version") {
			expectedVersion = argv[i + 1] ?? null;
			i += 1;
			if (!expectedVersion) {
				throw new Error("Missing value for --expected-version");
			}
		} else if (arg === "--skip-network") {
			skipNetwork = true;
		} else if (arg === "--r2") {
			r2 = true;
		} else if (arg.startsWith("--")) {
			throw new Error(`Unknown option: ${arg}`);
		} else {
			target = arg;
		}
	}
	if (r2 && target === DEFAULT_MANIFEST_URL) {
		target = `${R2_BASE_URL}/latest.json`;
	}
	return { target, expectedVersion, skipNetwork, r2 };
}

function decodeMinisignKeyId(text, label) {
	const lines = text
		.split(/\r?\n/)
		.map((line) => line.trim())
		.filter(Boolean);
	if (lines.length < 2) {
		throw new Error(`${label} is not valid minisign text`);
	}
	const payload = Buffer.from(lines[1], "base64");
	if (payload.length < 10) {
		throw new Error(`${label} payload is too short`);
	}
	return payload.subarray(2, 10).toString("hex");
}

function verifySignatureKeyId(encoded, expectedKeyId, label) {
	if (typeof encoded !== "string" || !encoded.trim()) {
		throw new Error(`${label} is missing its signature`);
	}
	const text = Buffer.from(encoded.trim(), "base64").toString("utf8");
	const keyId = decodeMinisignKeyId(text, label);
	if (keyId !== expectedKeyId) {
		throw new Error(
			`${label} was signed with key ${keyId}, expected ${expectedKeyId}`,
		);
	}
}

async function loadManifest(target) {
	if (/^https?:\/\//.test(target)) {
		const response = await fetch(target, {
			headers: { "cache-control": "no-cache" },
			redirect: "follow",
		});
		if (!response.ok) {
			throw new Error(`Failed to fetch ${target}: HTTP ${response.status}`);
		}
		return response.json();
	}
	return JSON.parse(await readFile(target, "utf8"));
}

async function checkRemoteAsset(url, label) {
	if (typeof url !== "string" || !url.startsWith("https://")) {
		throw new Error(`${label} URL must use HTTPS: ${String(url)}`);
	}
	const response = await fetch(url, { method: "HEAD", redirect: "follow" });
	if (!response.ok) {
		throw new Error(`${label} returned HTTP ${response.status}: ${url}`);
	}
	const contentLength = Number(response.headers.get("content-length") ?? "0");
	if (!Number.isFinite(contentLength) || contentLength <= 0) {
		throw new Error(`${label} returned invalid content-length: ${url}`);
	}
	return contentLength;
}

function formatBytes(bytes) {
	if (bytes === null) {
		return "skipped";
	}
	return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
}

async function verifyManifest(
	manifest,
	{ expectedKeyId, expectedVersion, skipNetwork, requiredPlatforms, label },
) {
	const errors = [];
	const version =
		typeof manifest.version === "string" ? manifest.version.trim() : "";
	if (!/^\d+\.\d+\.\d+$/.test(version)) {
		errors.push(
			`${label}: Invalid manifest version: ${JSON.stringify(manifest.version)}`,
		);
	}
	if (expectedVersion && version !== expectedVersion.replace(/^v/, "")) {
		errors.push(
			`${label}: Expected version ${expectedVersion}, got ${version}`,
		);
	}

	const platforms = manifest.platforms ?? {};
	const missingPlatforms = requiredPlatforms.filter(
		(platform) => !platforms[platform],
	);
	if (missingPlatforms.length > 0) {
		errors.push(`${label}: Missing platforms: ${missingPlatforms.join(", ")}`);
	}

	const rows = [];
	for (const platform of requiredPlatforms) {
		const entry = platforms[platform];
		if (!entry) {
			continue;
		}
		let assetSize = null;
		try {
			verifySignatureKeyId(
				entry.signature,
				expectedKeyId,
				`${label} ${platform} signature`,
			);
			if (!skipNetwork) {
				assetSize = await checkRemoteAsset(entry.url, `${label} ${platform}`);
				if (entry.fallback_url) {
					await checkRemoteAsset(
						entry.fallback_url,
						`${label} ${platform} fallback`,
					);
				}
			}
		} catch (error) {
			errors.push(error.message);
		}

		const deltas = Object.entries(entry.deltas ?? {});
		for (const [from, delta] of deltas) {
			try {
				verifySignatureKeyId(
					delta.signature,
					expectedKeyId,
					`${label} ${platform} delta ${from}`,
				);
				if (!skipNetwork) {
					await checkRemoteAsset(
						delta.url,
						`${label} ${platform} delta ${from}`,
					);
					if (delta.fallback_url) {
						await checkRemoteAsset(
							delta.fallback_url,
							`${label} ${platform} delta ${from} fallback`,
						);
					}
				}
			} catch (error) {
				errors.push(error.message);
			}
		}

		rows.push({
			platform,
			deltas: deltas.length,
			size: formatBytes(assetSize),
			url: entry.url,
			hasFallback: Boolean(entry.fallback_url),
		});
	}

	return { version, rows, errors };
}

async function main() {
	const { target, expectedVersion, skipNetwork, r2 } = parseArgs(
		process.argv.slice(2),
	);
	const expectedKeyId = decodeMinisignKeyId(
		await readFile(PUBLIC_KEY_PATH, "utf8"),
		PUBLIC_KEY_PATH,
	);
	const manifest = await loadManifest(target);
	const combined = await verifyManifest(manifest, {
		expectedKeyId,
		expectedVersion,
		skipNetwork,
		requiredPlatforms: REQUIRED_PLATFORMS,
		label: r2 ? "r2/latest.json" : "latest.json",
	});
	const errors = [...combined.errors];

	if (r2 && !skipNetwork) {
		for (const platform of REQUIRED_PLATFORMS) {
			const url = `${R2_BASE_URL}/${platform}.json`;
			try {
				const perPlatform = await loadManifest(url);
				const result = await verifyManifest(perPlatform, {
					expectedKeyId,
					expectedVersion: combined.version,
					skipNetwork,
					requiredPlatforms: [platform],
					label: `r2/${platform}.json`,
				});
				errors.push(...result.errors);
			} catch (error) {
				errors.push(`r2/${platform}.json: ${error.message}`);
			}
		}
	}

	if (errors.length > 0) {
		for (const error of errors) {
			console.error(`FAIL: ${error}`);
		}
		process.exitCode = 1;
		return;
	}

	console.log(
		`OK: Capwise ${combined.version} (${combined.rows.length}/${REQUIRED_PLATFORMS.length} platforms, key ${expectedKeyId}${r2 ? ", R2 + per-platform + fallback verified" : ""})`,
	);
	for (const row of combined.rows) {
		console.log(
			`- ${row.platform.padEnd(18)} ${row.size.padStart(10)}  deltas=${row.deltas}${row.hasFallback ? "  fallback=ok" : ""}  ${row.url}`,
		);
	}
}

main().catch((error) => {
	console.error(`FAIL: ${error.message}`);
	process.exitCode = 1;
});
