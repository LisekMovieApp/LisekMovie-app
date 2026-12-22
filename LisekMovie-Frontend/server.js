// Production server for the web app: the SvelteKit build (adapter-node)
// plus a reverse proxy for `/api/*` and `/iptv/*` — HTTP and WebSocket — to lisek-server,
// so browsers see one origin (cookies, no CORS) exactly as with `npm run dev`.
//
//   LISEK_API_URL   backend base URL (default http://127.0.0.1:8080)
//   PORT, HOST      where to listen (default 3000 on all interfaces)
//   TRUST_PROXY     this server sits behind another reverse proxy (Caddy,
//                   Traefik, nginx): keep its X-Forwarded-* headers instead
//                   of replacing them with this connection's address.
//                   Its address or network ("172.18.0.0/16, 10.0.0.2"), or
//                   1 for "every connection is that proxy's" (only when
//                   nothing else can reach this port).
//   LISEK_PROXY_SECRET   sent to lisek-server with every request; the same
//                   value there makes it believe the addresses passed on
//                   by this server only (Faza 49).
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
//   LISEK_CSP       enforce (default), report-only or off: the content
//                   security policy of the pages (Faza 49). Violations go to
//                   the server's log as warnings in both of the first modes.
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
import net from 'node:net';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { handler } from './build/handler.js';

const API = new URL(process.env.LISEK_API_URL ?? 'http://127.0.0.1:8080');
const PORT = Number(process.env.PORT ?? 3000);
const HOST = process.env.HOST ?? '0.0.0.0';
const PROXY_SECRET = process.env.LISEK_PROXY_SECRET ?? '';

/** `TRUST_PROXY` as a test of a connection's address. */
function trustedProxies(value) {
	const text = (value ?? '').trim();
	if (text === '' || text === '0') return () => false;
	if (text === '1') return () => true;
	const list = new net.BlockList();
	for (const part of text.split(',').map((p) => p.trim()).filter(Boolean)) {
		const [address, bits] = part.split('/');
		const family = net.isIP(address) === 6 ? 'ipv6' : 'ipv4';
		try {
			if (bits === undefined) list.addAddress(address, family);
			else list.addSubnet(address, Number(bits), family);
		} catch {
			console.warn(`LisekMovie web: ignoring "${part}" in TRUST_PROXY`);
		}
	}
	return (address) => {
		const plain = address.replace(/^::ffff:/, '');
		return net.isIP(plain) !== 0 && list.check(plain, net.isIP(plain) === 6 ? 'ipv6' : 'ipv4');
	};
}
const fromTrustedProxy = trustedProxies(process.env.TRUST_PROXY);

const CSP_MODE = ['enforce', 'report-only', 'off'].includes(process.env.LISEK_CSP ?? '') ? process.env.LISEK_CSP : 'enforce';
const CSP = 'content-security-policy';

/** Sent with every answer, unless lisek-server already says something else. */
const SECURITY_HEADERS = {
	'x-content-type-options': 'nosniff',
	'referrer-policy': 'same-origin',
	'x-frame-options': 'SAMEORIGIN',
	'permissions-policy':
		'fullscreen=(self), autoplay=(self), picture-in-picture=(self), screen-wake-lock=(self), clipboard-write=(self), ' +
		'camera=(), microphone=(), geolocation=(), payment=(), usb=(), serial=(), bluetooth=(), midi=(), display-capture=()'
};

/**
 * The pages' policy from the build, with this address's WebSockets (Safari
 * before 15.4 does not count them as 'self') and in the mode of LISEK_CSP.
 */
function applyCsp(req, res) {
	const set = res.setHeader.bind(res);
	res.setHeader = (name, value) => {
		if (String(name).toLowerCase() !== CSP) return set(name, value);
		if (CSP_MODE === 'off') return res;
		const host = String(req.headers['x-forwarded-host'] ?? req.headers.host ?? '').split(',')[0].trim();
		const sockets = /^[\w.-]+(?::\d+)?$|^\[[\da-f:.]+\](?::\d+)?$/i.test(host) ? ` ws://${host} wss://${host}` : '';
		const policy = String(value).replace(/connect-src [^;]*/, (d) => d + sockets);
		return set(CSP_MODE === 'report-only' ? `${CSP}-report-only` : CSP, policy);
	};
}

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
	const stream = fs.createReadStream(body).on('error', () => res.destroy());
	res.on('error', () => stream.destroy());
	res.on('close', () => stream.destroy());
	stream.pipe(res);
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

/** lisek-server's own addresses: the API and the IPTV export (`/iptv/…`). */
function isApi(url) {
	return /^\/(?:api|iptv)(?:[/?]|$)/.test(url);
}

/**
 * What lisek-server is told about the caller. Only this server and a proxy
 * named in TRUST_PROXY write these headers; whatever a browser sends in
 * them is dropped.
 */
function forwardHeaders(req) {
	const headers = {};
	for (const [name, value] of Object.entries(req.headers)) {
		if (!HOP.has(name) && name !== 'x-lisek-proxy-secret') headers[name] = value;
	}
	const client = (req.socket.remoteAddress ?? '').replace(/^::ffff:/, '');
	const behindProxy = fromTrustedProxy(client);
	if (!behindProxy || !headers['x-forwarded-for']) headers['x-forwarded-for'] = client;
	if (!behindProxy || !headers['x-forwarded-proto']) headers['x-forwarded-proto'] = req.socket.encrypted ? 'https' : 'http';
	if (!behindProxy || !headers['x-forwarded-host']) headers['x-forwarded-host'] = req.headers.host ?? '';
	if (PROXY_SECRET) headers['x-lisek-proxy-secret'] = PROXY_SECRET;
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

/**
 * Faza 49 (SEC-019): an `error` event without a listener ends the whole
 * process, so every request, answer and socket here has one, and when one
 * side is gone the other one is closed too.
 */
function proxy(req, res) {
	const upstream = http.request(upstreamOptions(req, forwardHeaders(req)), (answer) => {
		// The backend died in the middle of its answer: the client must not
		// take the shortened body for a complete one.
		answer.on('error', () => res.destroy());
		answer.on('aborted', () => res.destroy());
		if (res.destroyed) {
			answer.destroy();
			return;
		}
		res.writeHead(answer.statusCode ?? 502, answer.statusMessage, responseHeaders(answer.headers));
		answer.pipe(res);
	});
	upstream.on('error', () => {
		if (res.destroyed) return;
		if (!res.headersSent) {
			res.writeHead(502, { 'content-type': 'application/json' });
			res.end(JSON.stringify({ error_code: 'backend_unavailable' }));
		} else {
			res.destroy();
		}
	});
	req.on('error', () => upstream.destroy());
	res.on('error', () => upstream.destroy());
	// A viewer who closes the player stops the transfer (and the backend's work).
	res.on('close', () => {
		if (!res.writableFinished) upstream.destroy();
	});
	req.pipe(upstream);
}

function proxyUpgrade(req, socket, head) {
	let upstream = null;
	let upstreamSocket = null;
	// Node takes its own error handling off the socket when it emits
	// `upgrade`: from here on every reset of the client lands here. Closing
	// one side always closes the other.
	const close = () => {
		socket.destroy();
		upstreamSocket?.destroy();
		upstream?.destroy();
	};
	socket.on('error', close);
	socket.on('close', close);
	const headers = forwardHeaders(req);
	headers.connection = 'Upgrade';
	headers.upgrade = req.headers.upgrade ?? 'websocket';
	upstream = http.request(upstreamOptions(req, headers));
	upstream.on('error', close);
	upstream.on('upgrade', (answer, opened, upstreamHead) => {
		upstreamSocket = opened;
		opened.on('error', close);
		opened.on('close', close);
		if (socket.destroyed) {
			close();
			return;
		}
		const lines = [
			`HTTP/1.1 ${answer.statusCode ?? 101} ${answer.statusMessage ?? 'Switching Protocols'}`
		];
		for (let i = 0; i < answer.rawHeaders.length; i += 2) {
			lines.push(`${answer.rawHeaders[i]}: ${answer.rawHeaders[i + 1]}`);
		}
		socket.write(lines.join('\r\n') + '\r\n\r\n');
		if (upstreamHead?.length) socket.write(upstreamHead);
		if (head?.length) opened.write(head);
		opened.pipe(socket).pipe(opened);
	});
	upstream.on('response', (answer) => {
		// The backend refused the upgrade (e.g. 401): pass the status on.
		answer.on('error', close);
		answer.resume();
		if (socket.destroyed) return;
		socket.end(
			`HTTP/1.1 ${answer.statusCode} ${answer.statusMessage}\r\nconnection: close\r\ncontent-length: 0\r\n\r\n`
		);
	});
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
	for (const [name, value] of Object.entries(SECURITY_HEADERS)) res.setHeader(name, value);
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
	// `hooks.server.ts` passes the caller's address on when it asks the API
	// while rendering; never what the browser wrote there.
	const forwarded = forwardHeaders(req);
	req.headers['x-forwarded-for'] = forwarded['x-forwarded-for'];
	req.headers['x-forwarded-host'] = forwarded['x-forwarded-host'];
	req.headers['x-forwarded-proto'] = forwarded['x-forwarded-proto'];
	applyCsp(req, res);
	handler(req, res, () => notFound(res));
});

server.on('upgrade', (req, socket, head) => {
	if (isApi(req.url ?? '')) {
		proxyUpgrade(req, socket, head);
		return;
	}
	socket.on('error', () => socket.destroy());
	socket.destroy();
});

// Broken or half-sent requests: a short 400 when the client still listens.
server.on('clientError', (error, socket) => {
	if (error.code === 'ECONNRESET' || !socket.writable) {
		socket.destroy();
		return;
	}
	socket.end('HTTP/1.1 400 Bad Request\r\nconnection: close\r\ncontent-length: 0\r\n\r\n');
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
