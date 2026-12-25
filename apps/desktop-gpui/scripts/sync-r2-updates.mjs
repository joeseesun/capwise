import { execFileSync } from "node:child_process";
import { existsSync } from "node:fs";
import { mkdtemp, readFile, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { basename, dirname, join } from "node:path";

const DEFAULT_BUCKET = "capwise-updates";
const DEFAULT_DOMAIN = "https://capwise-updates.qiaomu.ai";
const REQUIRED_PLATFORMS = [
	"darwin-aarch64",
	"darwin-x86_64",
	"windows-x86_64",
	"linux-x86_64-deb",
];

function parseArgs(argv) {
	const positional = [];
	const searchDirs = [];
	let bucket = DEFAULT_BUCKET;
	let domain = DEFAULT_DOMAIN;
	let skipBinaries = false;

	for (let i = 0; i < argv.length; i += 1) {
		const arg = argv[i];
		if (arg === "--bucket") {
			bucket = argv[i + 1] ?? "";
			i += 1;
		} else if (arg === "--domain") {
			domain = (argv[i + 1] ?? "").replace(/\/+$/, "");
			i += 1;
		} else if (arg === "--dir") {
			const dir = argv[i + 1] ?? "";
			i += 1;
			if (!dir) {
				throw new Error("Missing value for --dir");
			}
			searchDirs.push(dir);
		} else if (arg === "--skip-binaries") {
			skipBinaries = true;
		} else if (arg.startsWith("--")) {
			throw new Error(`Unknown option: ${arg}`);
		} else {
			positional.push(arg);
		}
	}

	const [manifestPath, packagesDir] = positional;
	if (!manifestPath || !packagesDir || positional.length > 2) {
		throw new Error(
			"Usage: node sync-r2-updates.mjs <latest-json> <packages-dir> [--dir <extra-dir>] [--bucket capwise-updates] [--domain https://capwise-updates.qiaomu.ai] [--skip-binaries]",
		);
	}
	if (!bucket || !domain.startsWith("https://")) {
		throw new Error("Bucket must be non-empty and domain must use HTTPS");
	}
	return {
		manifestPath,
		searchDirs: [packagesDir, ...searchDirs, dirname(manifestPath)],
		bucket,
		domain,
		skipBinaries,
	};
}

function findLocalAsset(fileName, searchDirs) {
	for (const dir of searchDirs) {
		const candidate = join(dir, fileName);
		if (existsSync(candidate)) {
			return candidate;
		}
	}
	throw new Error(
		`Missing local asset ${fileName} in: ${searchDirs.join(", ")}`,
	);
}

function putR2Object(bucket, key, filePath, contentType, cacheControl) {
	const env = { ...process.env };
	delete env.CLOUDFLARE_API_TOKEN;
	execFileSync(
		"wrangler",
		[
			"r2",
			"object",
			"put",
			`${bucket}/${key}`,
			"--file",
			filePath,
			"--remote",
			"--content-type",
			contentType,
			"--cache-control",
			cacheControl,
		],
		{ env, stdio: "inherit" },
	);
}

function assetNameFromUrl(url) {
	const parsed = new URL(url);
	const name = basename(parsed.pathname);
	if (!name) {
		throw new Error(`Invalid asset URL: ${url}`);
	}
	return name;
}

async function main() {
	const { manifestPath, searchDirs, bucket, domain, skipBinaries } = parseArgs(
		process.argv.slice(2),
	);
	const manifest = JSON.parse(await readFile(manifestPath, "utf8"));
	const version =
		typeof manifest.version === "string" ? manifest.version.trim() : "";
	if (!/^\d+\.\d+\.\d+$/.test(version)) {
		throw new Error(
			`Manifest must have a stable semver version, got ${JSON.stringify(manifest.version)}`,
		);
	}

	const platforms = manifest.platforms ?? {};
	const missing = REQUIRED_PLATFORMS.filter((platform) => !platforms[platform]);
	if (missing.length > 0) {
		throw new Error(`Manifest is missing platforms: ${missing.join(", ")}`);
	}

	const uploads = new Map();
	const mirroredPlatforms = {};
	for (const platform of REQUIRED_PLATFORMS) {
		const entry = platforms[platform];
		const assetName = assetNameFromUrl(entry.url);
		const key = `releases/v${version}/${assetName}`;
		if (!skipBinaries) {
			uploads.set(key, findLocalAsset(assetName, searchDirs));
		}

		const mirrored = {
			url: `${domain}/${key}`,
			fallback_url: entry.url,
			signature: entry.signature,
		};

		if (entry.deltas && Object.keys(entry.deltas).length > 0) {
			const mirroredDeltas = {};
			for (const [from, delta] of Object.entries(entry.deltas)) {
				const deltaName = assetNameFromUrl(delta.url);
				const deltaKey = `releases/v${version}/${deltaName}`;
				if (!skipBinaries) {
					uploads.set(deltaKey, findLocalAsset(deltaName, searchDirs));
				}
				mirroredDeltas[from] = {
					url: `${domain}/${deltaKey}`,
					fallback_url: delta.url,
					signature: delta.signature,
				};
			}
			mirrored.deltas = mirroredDeltas;
		}

		mirroredPlatforms[platform] = mirrored;
	}

	if (!skipBinaries) {
		console.log(`Uploading ${uploads.size} binary assets to R2 ${bucket}...`);
		for (const [key, localPath] of uploads) {
			console.log(`-> ${key}`);
			putR2Object(
				bucket,
				key,
				localPath,
				"application/octet-stream",
				"public, max-age=31536000, immutable",
			);
		}
	}

	const tempDir = await mkdtemp(join(tmpdir(), "capwise-r2-manifests-"));
	try {
		const manifestCacheControl = "public, max-age=60, must-revalidate";
		for (const platform of REQUIRED_PLATFORMS) {
			const perPlatform = {
				version,
				notes: manifest.notes ?? "",
				pub_date: manifest.pub_date ?? new Date().toISOString(),
				platforms: {
					[platform]: mirroredPlatforms[platform],
				},
			};
			const file = join(tempDir, `${platform}.json`);
			await writeFile(file, `${JSON.stringify(perPlatform, null, 2)}\n`);
			putR2Object(
				bucket,
				`channels/stable/${platform}.json`,
				file,
				"application/json; charset=utf-8",
				manifestCacheControl,
			);
		}

		const combined = {
			...manifest,
			platforms: mirroredPlatforms,
		};
		const combinedFile = join(tempDir, "latest.json");
		await writeFile(combinedFile, `${JSON.stringify(combined, null, 2)}\n`);
		putR2Object(
			bucket,
			"channels/stable/latest.json",
			combinedFile,
			"application/json; charset=utf-8",
			manifestCacheControl,
		);
	} finally {
		await rm(tempDir, { recursive: true, force: true });
	}

	console.log(
		`Synced Capwise ${version} manifests to ${domain}/channels/stable/`,
	);
}

main().catch((error) => {
	console.error(`FAIL: ${error.message}`);
	process.exitCode = 1;
});
