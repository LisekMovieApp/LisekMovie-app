// Production server for the web app: the SvelteKit build (adapter-node)
// plus a reverse proxy for `/api/*` — HTTP and WebSocket — to lisek-server,
// so browsers see one origin (cookies, no CORS) exactly as with `npm run dev`.
//
//   LISEK_API_URL   backend base URL (default http://127.0.0.1:8080)
//   PORT, HOST      where to listen (default 3000 on all interfaces)
//   TRUST_PROXY=1   this server sits behind another reverse proxy (Caddy,
//                   Traefik, nginx): keep its X-Forwarded-* headers instead
//                   of replacing them with this connection's address.
//
//   LISEK_WEB_PREVIOUS   folders (build/client of earlier versions, separated
//                        by the system's path separator) whose hashed files
//                        are still served, so tabs opened before an update
//                        keep working. Default: ../<app>.prev/web/build/client
//                        when update-linux.sh left the previous version there.
//   LISEK_WEB_ARCHIVE    a folder kept across updates (Docker volume): each
//                        version copies its hashed files there at start; this
//                        and the previous version are kept, older ones go.
//
// `/healthz` answers 200 for container health checks.
//
// Faza 47: a missing file (`/_app/…`, `.js`, `.css`, images, fonts) is a
// short 404 with `Cache-Control: no-store`, never the app's HTML page;
// pages and `/_app/version.json` are `no-cache`; hashed files keep
// SvelteKit's `immutable`; every answer says the version
// (`X-Lisek-Web-Version`).
import fs from 'node:fs';
import http from 'node:http';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { handler } from './build/handler.js';

const API = new URL(process.env.LISEK_API_URL ?? 'http://127.0.0.1:8080');
const PORT = Number(process.env.PORT ?? 3000);
const HOST = process.env.HOST ?? '0.0.0.0';
const TRUST_PROXY = process.env.TRUST_PROXY === '1';

const HERE = path.dirname(fileURLToPath(import.meta.url));
const CLIENT = path.join(HERE, 'build', 'client');

function readVersion(dir) {
	try {
		return JSON.parse(fs.readFileSync(path.join(dir, '_app', 'version.json'), 'utf8')).version ?? '';
	} catch {
		return '';
	}
}
const VERSION = String(readVersion(CLIENT));

/** Keeps this version's hashed files in the archive (and one version before). */
function archiveFiles(archive) {
	if (!archive || !VERSION) return [];
	try {
		const own = path.join(archive, VERSION.replace(/[^\w.-]/g, '_'));
		if (!fs.existsSync(path.join(own, '.complete'))) {
			fs.cpSync(path.join(CLIENT, '_app', 'immutable'), path.join(own, '_app', 'immutable'), { recursive: true });
			fs.writeFileSync(path.join(own, '.complete'), new Date().toISOString());
		}
		const kept = fs
			.readdirSync(archive, { withFileTypes: true })
			.filter((d) => d.isDirectory() && fs.existsSync(path.join(archive, d.name, '.complete')))
			.map((d) => ({ dir: path.join(archive, d.name), at: fs.statSync(path.join(archive, d.name, '.complete')).mtimeMs }))
			.sort((a, b) => b.at - a.at);
		const others = kept.filter((k) => k.dir !== own);
		for (const old of others.slice(1)) fs.rmSync(old.dir, { recursive: true, force: true });
		return others.slice(0, 1).map((k) => k.dir);
	} catch (error) {
		console.warn(`LisekMovie web: the archive of earlier files is not available (${error.message})`);
		return [];
	}
}

function previousFolders() {
	const listed = (process.env.LISEK_WEB_PREVIOUS ?? '').split(path.delimiter).filter(Boolean);
	// update-linux.sh: <prefix>/app/web is running, <prefix>/app.prev/web the version before.
	const app = path.dirname(HERE);
	const auto = path.join(`${app}.prev`, 'web', 'build', 'client');
	const folders = [...listed, ...(fs.existsSync(auto) ? [auto] : []), ...archiveFiles(process.env.LISEK_WEB_ARCHIVE)];
	return [...new Set(folders.map((f) => path.resolve(f)))].filter((f) => f !== CLIENT);
}
const PREVIOUS = previousFolders();

const ASSET = /\.(?:m?js|css|map|json|wasm|png|jpe?g|gif|webp|avif|svg|ico|woff2?|ttf|otf|txt|webmanifest|xml|br|gz|pdf)$/i;
const TYPES = {
	'.js': 'text/javascript; charset=utf-8',
	'.mjs': 'text/javascript; charset=utf-8',
	'.css': 'text/css; charset=utf-8',
	'.map': 'application/json; charset=utf-8',
	'.json': 'application/json; charset=utf-8',
	'.wasm': 'application/wasm',
	'.svg': 'image/svg+xml',
	'.png': 'image/png',
	'.jpg': 'image/jpeg',
	'.jpeg': 'image/jpeg',
	'.webp': 'image/webp',
	'.avif': 'image/avif',
	'.woff2': 'font/woff2',
	'.woff': 'font/woff',
	'.ttf': 'font/ttf'
};

/** A file of `folder` for `pathname`, or null (never outside the folder). */
function fileIn(folder, pathname) {
	const file = path.resolve(folder, '.' + pathname);
	if (!file.startsWith(folder + path.sep)) return null;
	try {
		return fs.statSync(file).isFile() ? file : null;
	} catch {
		return null;
	}
}

function notFound(res) {
	res.writeHead(404, { 'content-type': 'text/plain; charset=utf-8', 'cache-control': 'no-store' });
	res.end('Not found');
}

/** A hashed file of an earlier version (a tab opened before the update). */
function servePrevious(req, res, file) {
	const accepts = String(req.headers['accept-encoding'] ?? '');
	let body = file;
	const headers = {
		'content-type': TYPES[path.extname(file).toLowerCase()] ?? 'application/octet-stream',
		'cache-control': 'public, max-age=31536000, immutable',
		vary: 'Accept-Encoding'
	};
	for (const [encoding, suffix] of [['br', '.br'], ['gzip', '.gz']]) {
		if (accepts.includes(encoding) && fs.existsSync(file + suffix)) {
			body = file + suffix;
			headers['content-encoding'] = encoding;
			break;
		}
	}
	headers['content-length'] = fs.statSync(body).size;
	res.writeHead(200, headers);
	if (req.method === 'HEAD') return res.end();
	fs.createReadStream(body).on('error', () => res.destroy()).pipe(res);
}

/**
 * Static files the app does not have are a plain 404 (no HTML page that a
 * browser would try to run as a script); hashed files of the previous
 * version still come. True when this function answered.
 */
function staticAnswer(req, res, pathname) {
	// SvelteKit's own endpoints: page data and remote functions.
	if (pathname.endsWith('__data.json') || pathname.endsWith('/__route.js') || pathname.startsWith('/_app/remote/')) return false;
	if (!pathname.startsWith('/_app/') && !ASSET.test(pathname)) return false;
	if (fileIn(CLIENT, pathname)) return false;
	if (pathname.startsWith('/_app/immutable/')) {
		for (const folder of PREVIOUS) {
			const file = fileIn(folder, pathname);
			if (file) {
				servePrevious(req, res, file);
				return true;
			}
		}
	}
	notFound(res);
	return true;
}

// Hop-by-hop headers (RFC 9110 §7.6.1) are not forwarded.
const HOP = new Set([
	'connection',
	'keep-alive',
	'proxy-connection',
	'proxy-authenticate',
	'proxy-authorization',
	'te',
	'trailer',
	'transfer-encoding',
	'upgrade'
]);

function isApi(url) {
	return url === '/api' || url.startsWith('/api/') || url.startsWith('/api?');
}

function forwardHeaders(req) {
	const headers = {};
	for (const [name, value] of Object.entries(req.headers)) {
		if (!HOP.has(name)) headers[name] = value;
	}
	const client = req.socket.remoteAddress ?? '';
	if (TRUST_PROXY && req.headers['x-forwarded-for']) {
		headers['x-forwarded-for'] = `${req.headers['x-forwarded-for']}, ${client}`;
	} else {
		// Never pass on a client-supplied address: the backend trusts this hop.
		headers['x-forwarded-for'] = client;
		headers['x-forwarded-proto'] = req.socket.encrypted ? 'https' : 'http';
		headers['x-forwarded-host'] = req.headers.host ?? '';
	}
	headers.host = API.host;
	return headers;
}

function responseHeaders(headers) {
	const out = {};
	for (const [name, value] of Object.entries(headers)) {
		if (!HOP.has(name) && value !== undefined) out[name] = value;
	}
	return out;
}

function upstreamOptions(req, headers) {
	return {
		protocol: API.protocol,
		hostname: API.hostname,
		port: API.port || (API.protocol === 'https:' ? 443 : 80),
		method: req.method,
		path: req.url,
		headers
	};
}

function proxy(req, res) {
	const upstream = http.request(upstreamOptions(req, forwardHeaders(req)), (answer) => {
		res.writeHead(answer.statusCode ?? 502, answer.statusMessage, responseHeaders(answer.headers));
		answer.pipe(res);
	});
	upstream.on('error', () => {
		if (!res.headersSent) {
			res.writeHead(502, { 'content-type': 'application/json' });
			res.end(JSON.stringify({ error_code: 'backend_unavailable' }));
		} else {
			res.destroy();
		}
	});
	// A viewer who closes the player stops the transfer (and the backend's work).
	res.on('close', () => {
		if (!res.writableFinished) upstream.destroy();
	});
	req.pipe(upstream);
}

function proxyUpgrade(req, socket, head) {
	const headers = forwardHeaders(req);
	headers.connection = 'Upgrade';
	headers.upgrade = req.headers.upgrade ?? 'websocket';
	const upstream = http.request(upstreamOptions(req, headers));
	upstream.on('upgrade', (answer, upstreamSocket, upstreamHead) => {
		const lines = [
			`HTTP/1.1 ${answer.statusCode ?? 101} ${answer.statusMessage ?? 'Switching Protocols'}`
		];
		for (let i = 0; i < answer.rawHeaders.length; i += 2) {
			lines.push(`${answer.rawHeaders[i]}: ${answer.rawHeaders[i + 1]}`);
		}
		socket.write(lines.join('\r\n') + '\r\n\r\n');
		if (upstreamHead?.length) socket.write(upstreamHead);
		if (head?.length) upstreamSocket.write(head);
		upstreamSocket.pipe(socket).pipe(upstreamSocket);
		upstreamSocket.on('error', () => socket.destroy());
		socket.on('error', () => upstreamSocket.destroy());
	});
	upstream.on('response', (answer) => {
		// The backend refused the upgrade (e.g. 401): pass the status on.
		socket.end(
			`HTTP/1.1 ${answer.statusCode} ${answer.statusMessage}\r\nconnection: close\r\n\r\n`
		);
	});
	upstream.on('error', () => socket.destroy());
	upstream.end();
}

const server = http.createServer((req, res) => {
	const url = req.url ?? '/';
	if (url === '/healthz') {
		res.writeHead(200, { 'content-type': 'text/plain' });
		res.end('ok');
		return;
	}
	if (VERSION) res.setHeader('x-lisek-web-version', VERSION);
	if (isApi(url)) {
		proxy(req, res);
		return;
	}
	let pathname;
	try {
		pathname = decodeURIComponent(new URL(url, 'http://web').pathname);
	} catch {
		notFound(res);
		return;
	}
	if ((req.method === 'GET' || req.method === 'HEAD') && staticAnswer(req, res, pathname)) return;
	// Pages and version.json are asked again every time; hashed files get
	// SvelteKit's own `immutable` (it replaces this one).
	if (!pathname.startsWith('/_app/immutable/')) res.setHeader('cache-control', 'no-cache');
	handler(req, res, () => notFound(res));
});

server.on('upgrade', (req, socket, head) => {
	if (isApi(req.url ?? '')) proxyUpgrade(req, socket, head);
	else socket.destroy();
});

// HLS segments may take a while on a cold transcode; the backend has its
// own timeouts.
server.requestTimeout = 0;
server.headersTimeout = 60_000;
server.keepAliveTimeout = 65_000;

server.listen(PORT, HOST, () => {
	console.log(`LisekMovie web on http://${HOST}:${PORT} (API: ${API.origin}, version ${VERSION || '?'})`);
	if (PREVIOUS.length) console.log(`LisekMovie web: files of earlier versions from ${PREVIOUS.join(', ')}`);
});

for (const signal of ['SIGINT', 'SIGTERM']) {
	process.on(signal, () => {
		server.close(() => process.exit(0));
		setTimeout(() => process.exit(0), 5_000).unref();
	});
}
