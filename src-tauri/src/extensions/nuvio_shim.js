(function () {
  "use strict";

  globalThis.global = globalThis;
  globalThis.self = globalThis;
  if (!globalThis.process) {
    globalThis.process = { env: {} };
  }
  globalThis.module = { exports: {} };
  globalThis.exports = globalThis.module.exports;

  // --- Timers & AbortController ---
  const __ws_timers = [];
  let __ws_timer_seq = 1;

  globalThis.setTimeout = function (fn, delay) {
    const args = Array.prototype.slice.call(arguments, 2);
    const id = __ws_timer_seq++;
    if (typeof fn === "function") {
      __ws_timers.push({
        id: id,
        fn: fn,
        delay: Math.max(0, Number(delay) || 0),
        args: args,
        cancelled: false,
      });
    }
    return id;
  };
  globalThis.clearTimeout = function (id) {
    for (let i = 0; i < __ws_timers.length; i++) {
      if (__ws_timers[i].id === id) {
        __ws_timers[i].cancelled = true;
        break;
      }
    }
  };
  globalThis.setInterval = function () {
    return 0;
  };
  globalThis.clearInterval = function () {};

  globalThis.__ws_has_pending_timers = function () {
    for (let i = 0; i < __ws_timers.length; i++) {
      if (!__ws_timers[i].cancelled) return true;
    }
    return false;
  };
  globalThis.__ws_next_timer_delay = function () {
    let best = Infinity;
    for (let i = 0; i < __ws_timers.length; i++) {
      if (!__ws_timers[i].cancelled && __ws_timers[i].delay < best) {
        best = __ws_timers[i].delay;
      }
    }
    return best === Infinity ? -1 : best;
  };
  globalThis.__ws_flush_next_timer = function () {
    let bestIdx = -1;
    let bestDelay = Infinity;
    for (let i = 0; i < __ws_timers.length; i++) {
      const t = __ws_timers[i];
      if (!t.cancelled && t.delay < bestDelay) {
        bestDelay = t.delay;
        bestIdx = i;
      }
    }
    if (bestIdx === -1) return -1;
    const picked = __ws_timers.splice(bestIdx, 1)[0];
    picked.fn.apply(null, picked.args);
    return picked.delay;
  };

  class AbortSignal {
    constructor() {
      this.aborted = false;
      this.reason = undefined;
      this._listeners = [];
    }
    addEventListener(type, listener) {
      if (type === "abort" && typeof listener === "function") {
        this._listeners.push(listener);
      }
    }
    removeEventListener(type, listener) {
      if (type === "abort") {
        this._listeners = this._listeners.filter((l) => l !== listener);
      }
    }
    throwIfAborted() {
      if (this.aborted) {
        throw this.reason || new Error("Aborted");
      }
    }
    static timeout(ms) {
      const ctrl = new AbortController();
      globalThis.setTimeout(() => ctrl.abort(new Error("Timeout")), ms);
      return ctrl.signal;
    }
  }

  class AbortController {
    constructor() {
      this.signal = new AbortSignal();
    }
    abort(reason) {
      if (this.signal.aborted) return;
      this.signal.aborted = true;
      this.signal.reason = reason !== undefined ? reason : new Error("Aborted");
      const list = this.signal._listeners.slice();
      for (let i = 0; i < list.length; i++) {
        try {
          list[i]({ type: "abort" });
        } catch (_) {}
      }
    }
  }

  globalThis.AbortSignal = AbortSignal;
  globalThis.AbortController = AbortController;

  // --- FormData & XMLHttpRequest ---
  class FormData {
    constructor() {
      this._entries = [];
    }
    append(name, value) {
      this._entries.push([String(name), value === undefined || value === null ? "" : String(value)]);
    }
    set(name, value) {
      const k = String(name);
      this._entries = this._entries.filter((e) => e[0] !== k);
      this.append(k, value);
    }
    get(name) {
      const k = String(name);
      for (let i = 0; i < this._entries.length; i++) {
        if (this._entries[i][0] === k) return this._entries[i][1];
      }
      return null;
    }
    getAll(name) {
      const k = String(name);
      const out = [];
      for (let i = 0; i < this._entries.length; i++) {
        if (this._entries[i][0] === k) out.push(this._entries[i][1]);
      }
      return out;
    }
    has(name) {
      const k = String(name);
      return this._entries.some((e) => e[0] === k);
    }
    delete(name) {
      const k = String(name);
      this._entries = this._entries.filter((e) => e[0] !== k);
    }
    entries() {
      return this._entries.slice()[Symbol.iterator]();
    }
    keys() {
      return this._entries.map((e) => e[0])[Symbol.iterator]();
    }
    values() {
      return this._entries.map((e) => e[1])[Symbol.iterator]();
    }
    forEach(cb, thisArg) {
      for (let i = 0; i < this._entries.length; i++) {
        cb.call(thisArg, this._entries[i][1], this._entries[i][0], this);
      }
    }
    [Symbol.iterator]() {
      return this.entries();
    }
    _toUrlEncoded() {
      const sp = new URLSearchParams();
      for (let i = 0; i < this._entries.length; i++) {
        sp.append(this._entries[i][0], this._entries[i][1]);
      }
      return sp.toString();
    }
  }
  globalThis.FormData = FormData;

  class XMLHttpRequest {
    constructor() {
      this.readyState = 0;
      this.status = 0;
      this.statusText = "";
      this.responseURL = "";
      this.responseText = "";
      this.response = "";
      this.responseType = "";
      this.timeout = 0;
      this.withCredentials = false;
      this.onreadystatechange = null;
      this.onload = null;
      this.onerror = null;
      this.onloadend = null;
      this.onabort = null;
      this._method = "GET";
      this._url = "";
      this._headers = Object.create(null);
      this._respHeaders = new Headers();
      this._listeners = Object.create(null);
      this._ctrl = null;
    }
    open(method, url) {
      this._method = String(method || "GET").toUpperCase();
      this._url = String(url || "");
      this._headers = Object.create(null);
      this._setReadyState(1);
    }
    setRequestHeader(name, value) {
      this._headers[String(name)] = String(value);
    }
    getResponseHeader(name) {
      return this._respHeaders.get(name);
    }
    getAllResponseHeaders() {
      const lines = [];
      this._respHeaders.forEach((v, k) => lines.push(k + ": " + v));
      return lines.join("\r\n");
    }
    addEventListener(type, fn) {
      if (typeof fn !== "function") return;
      if (!this._listeners[type]) this._listeners[type] = [];
      this._listeners[type].push(fn);
    }
    removeEventListener(type, fn) {
      if (!this._listeners[type]) return;
      this._listeners[type] = this._listeners[type].filter((l) => l !== fn);
    }
    _emit(type, ev) {
      const prop = this["on" + type];
      if (typeof prop === "function") {
        try { prop.call(this, ev || { type: type }); } catch (_) {}
      }
      const list = this._listeners[type];
      if (list) {
        for (let i = 0; i < list.length; i++) {
          try { list[i].call(this, ev || { type: type }); } catch (_) {}
        }
      }
    }
    _setReadyState(state) {
      this.readyState = state;
      this._emit("readystatechange", { type: "readystatechange" });
    }
    abort() {
      if (this._ctrl) {
        this._ctrl.abort(new Error("Aborted"));
      }
      this._emit("abort", { type: "abort" });
    }
    send(body) {
      const ctrl = new AbortController();
      this._ctrl = ctrl;
      const init = {
        method: this._method,
        headers: this._headers,
        signal: ctrl.signal,
      };
      if (body !== undefined && body !== null && this._method !== "GET" && this._method !== "HEAD") {
        init.body = body;
      }
      globalThis.fetch(this._url, init).then(
        (resp) => {
          this.status = resp.status;
          this.statusText = resp.statusText;
          this.responseURL = resp.url;
          this._respHeaders = resp.headers;
          this._setReadyState(2);
          return resp.text().then((text) => {
            this.responseText = text;
            if (this.responseType === "json") {
              try { this.response = JSON.parse(text); } catch (_) { this.response = null; }
            } else if (this.responseType === "arraybuffer") {
              this.response = __ws_utf8_encode(text).buffer;
            } else {
              this.response = text;
            }
            this._setReadyState(4);
            this._emit("load", { type: "load" });
            this._emit("loadend", { type: "loadend" });
          });
        },
        (err) => {
          this.status = 0;
          this.statusText = "";
          this._setReadyState(4);
          this._emit("error", { type: "error", error: err });
          this._emit("loadend", { type: "loadend" });
        }
      );
    }
  }
  XMLHttpRequest.UNSENT = 0;
  XMLHttpRequest.OPENED = 1;
  XMLHttpRequest.HEADERS_RECEIVED = 2;
  XMLHttpRequest.LOADING = 3;
  XMLHttpRequest.DONE = 4;
  globalThis.XMLHttpRequest = XMLHttpRequest;

  // --- Headers & fetch ---
  class Headers {
    constructor(init) {
      this._map = Object.create(null);
      if (!init) return;
      if (init instanceof Headers) {
        const keys = Object.keys(init._map);
        for (let i = 0; i < keys.length; i++) {
          this._map[keys[i]] = init._map[keys[i]];
        }
      } else if (Array.isArray(init)) {
        for (let i = 0; i < init.length; i++) {
          if (init[i] && init[i].length >= 2) {
            this.append(init[i][0], init[i][1]);
          }
        }
      } else if (typeof init === "object") {
        const keys = Object.keys(init);
        for (let i = 0; i < keys.length; i++) {
          this.set(keys[i], init[keys[i]]);
        }
      }
    }
    _k(name) {
      return String(name || "").toLowerCase();
    }
    get(name) {
      const k = this._k(name);
      return Object.prototype.hasOwnProperty.call(this._map, k) ? this._map[k] : null;
    }
    has(name) {
      return Object.prototype.hasOwnProperty.call(this._map, this._k(name));
    }
    set(name, value) {
      this._map[this._k(name)] = String(value);
    }
    append(name, value) {
      const k = this._k(name);
      if (Object.prototype.hasOwnProperty.call(this._map, k)) {
        this._map[k] = this._map[k] + ", " + String(value);
      } else {
        this._map[k] = String(value);
      }
    }
    delete(name) {
      delete this._map[this._k(name)];
    }
    entries() {
      const selfMap = this._map;
      return Object.keys(selfMap)
        .map((k) => [k, selfMap[k]])
        [Symbol.iterator]();
    }
    keys() {
      return Object.keys(this._map)[Symbol.iterator]();
    }
    values() {
      const selfMap = this._map;
      return Object.keys(selfMap)
        .map((k) => selfMap[k])
        [Symbol.iterator]();
    }
    forEach(cb, thisArg) {
      const keys = Object.keys(this._map);
      for (let i = 0; i < keys.length; i++) {
        cb.call(thisArg, this._map[keys[i]], keys[i], this);
      }
    }
    [Symbol.iterator]() {
      return this.entries();
    }
  }
  globalThis.Headers = Headers;

  function __ws_utf8_encode(str) {
    const out = [];
    for (let i = 0; i < str.length; i++) {
      let code = str.charCodeAt(i);
      if (code >= 0xd800 && code <= 0xdbff && i + 1 < str.length) {
        const next = str.charCodeAt(i + 1);
        if (next >= 0xdc00 && next <= 0xdfff) {
          code = ((code - 0xd800) << 10) + (next - 0xdc00) + 0x10000;
          i++;
        }
      }
      if (code < 0x80) {
        out.push(code);
      } else if (code < 0x800) {
        out.push(0xc0 | (code >> 6), 0x80 | (code & 0x3f));
      } else if (code < 0x10000) {
        out.push(
          0xe0 | (code >> 12),
          0x80 | ((code >> 6) & 0x3f),
          0x80 | (code & 0x3f)
        );
      } else {
        out.push(
          0xf0 | (code >> 18),
          0x80 | ((code >> 12) & 0x3f),
          0x80 | ((code >> 6) & 0x3f),
          0x80 | (code & 0x3f)
        );
      }
    }
    return new Uint8Array(out);
  }

  function __ws_utf8_decode(bytes) {
    let out = "";
    let i = 0;
    while (i < bytes.length) {
      const b0 = bytes[i++];
      if (b0 < 0x80) {
        out += String.fromCharCode(b0);
      } else if ((b0 & 0xe0) === 0xc0 && i < bytes.length) {
        const b1 = bytes[i++];
        out += String.fromCharCode(((b0 & 0x1f) << 6) | (b1 & 0x3f));
      } else if ((b0 & 0xf0) === 0xe0 && i + 1 < bytes.length) {
        const b1 = bytes[i++];
        const b2 = bytes[i++];
        out += String.fromCharCode(
          ((b0 & 0x0f) << 12) | ((b1 & 0x3f) << 6) | (b2 & 0x3f)
        );
      } else if ((b0 & 0xf8) === 0xf0 && i + 2 < bytes.length) {
        const b1 = bytes[i++];
        const b2 = bytes[i++];
        const b3 = bytes[i++];
        const cp =
          ((b0 & 0x07) << 18) |
          ((b1 & 0x3f) << 12) |
          ((b2 & 0x3f) << 6) |
          (b3 & 0x3f);
        const adj = cp - 0x10000;
        out += String.fromCharCode(
          0xd800 + (adj >> 10),
          0xdc00 + (adj & 0x3ff)
        );
      } else {
        out += "\ufffd";
      }
    }
    return out;
  }

  const B64_CHARS =
    "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

  function __ws_bytes_to_b64(bytes) {
    let out = "";
    for (let i = 0; i < bytes.length; i += 3) {
      const a = bytes[i];
      const b = i + 1 < bytes.length ? bytes[i + 1] : 0;
      const c = i + 2 < bytes.length ? bytes[i + 2] : 0;
      const triple = (a << 16) | (b << 8) | c;
      out += B64_CHARS[(triple >> 18) & 63];
      out += B64_CHARS[(triple >> 12) & 63];
      out += i + 1 < bytes.length ? B64_CHARS[(triple >> 6) & 63] : "=";
      out += i + 2 < bytes.length ? B64_CHARS[triple & 63] : "=";
    }
    return out;
  }

  function __ws_b64_to_bytes(str) {
    const clean = String(str || "")
      .replace(/-/g, "+")
      .replace(/_/g, "/")
      .replace(/[^A-Za-z0-9+/=]/g, "");
    const out = [];
    for (let i = 0; i < clean.length; i += 4) {
      const c0 = B64_CHARS.indexOf(clean[i]);
      const c1 = B64_CHARS.indexOf(clean[i + 1]);
      const c2 = clean[i + 2] === "=" ? -1 : B64_CHARS.indexOf(clean[i + 2]);
      const c3 = clean[i + 3] === "=" ? -1 : B64_CHARS.indexOf(clean[i + 3]);
      if (c0 < 0 || c1 < 0) break;
      out.push((c0 << 2) | (c1 >> 4));
      if (c2 >= 0) out.push(((c1 & 15) << 4) | (c2 >> 2));
      if (c3 >= 0) out.push(((c2 & 3) << 6) | c3);
    }
    return new Uint8Array(out);
  }

  function __ws_hex_to_bytes(str) {
    const clean = String(str || "").replace(/[^0-9a-fA-F]/g, "");
    const len = Math.floor(clean.length / 2);
    const out = new Uint8Array(len);
    for (let i = 0; i < len; i++) {
      out[i] = parseInt(clean.slice(i * 2, i * 2 + 2), 16);
    }
    return out;
  }

  function __ws_bytes_to_hex(bytes) {
    let out = "";
    for (let i = 0; i < bytes.length; i++) {
      const h = bytes[i].toString(16);
      out += h.length === 1 ? "0" + h : h;
    }
    return out;
  }

  // Browser-compatible Latin-1 binary-safe atob/btoa (preserves bytes 0x80..0xFF)
  globalThis.btoa = function (input) {
    const str = input === undefined ? "" : String(input);
    const bytes = new Uint8Array(str.length);
    for (let i = 0; i < str.length; i++) {
      bytes[i] = str.charCodeAt(i) & 0xff;
    }
    return __ws_bytes_to_b64(bytes);
  };
  globalThis.atob = function (input) {
    const bytes = __ws_b64_to_bytes(input);
    let out = "";
    for (let i = 0; i < bytes.length; i++) {
      out += String.fromCharCode(bytes[i]);
    }
    return out;
  };

  class NuvioURL {
    constructor(input, base) {
      let raw = String(input || "").trim();
      if (base && !/^[a-zA-Z][a-zA-Z0-9+.-]*:/.test(raw)) {
        const b = String(base).trim();
        if (raw.startsWith("/")) {
          const bm = /^([a-zA-Z][a-zA-Z0-9+.-]*:\/\/[^/?#]+)/.exec(b);
          raw = (bm ? bm[1] : b.replace(/\/+$/, "")) + raw;
        } else {
          raw = b.replace(/\/[^/?#]*([?#].*)?$/, "/") + raw;
        }
      }
      const m = /^([a-zA-Z][a-zA-Z0-9+.-]*:)\/\/([^/?#]+)(\/[^?#]*)?(\?[^#]*)?(#.*)?$/.exec(raw);
      this.protocol = m ? m[1] : "";
      this.host = m ? m[2] : "";
      const hostParts = this.host.split(":");
      this.hostname = hostParts[0] || "";
      this.port = hostParts.length > 1 ? hostParts[1] : "";
      this.origin = m ? this.protocol + "//" + this.host : "";
      this.pathname = (m && m[3]) || "/";
      this.hash = (m && m[5]) || "";
      this.searchParams = new URLSearchParams((m && m[4]) || "");
    }
    get search() {
      const q = this.searchParams.toString();
      return q ? "?" + q : "";
    }
    set search(value) {
      this.searchParams = new URLSearchParams(String(value || ""));
    }
    get href() {
      return this.origin + this.pathname + this.search + this.hash;
    }
    set href(value) {
      const updated = new NuvioURL(value);
      this.protocol = updated.protocol;
      this.host = updated.host;
      this.hostname = updated.hostname;
      this.port = updated.port;
      this.origin = updated.origin;
      this.pathname = updated.pathname;
      this.hash = updated.hash;
      this.searchParams = updated.searchParams;
    }
    toString() {
      return this.href;
    }
  }
  globalThis.URL = NuvioURL;

  class TextEncoder {
    encode(input) {
      return __ws_utf8_encode(input === undefined ? "" : String(input));
    }
  }
  class TextDecoder {
    decode(input) {
      if (!input) return "";
      const bytes =
        input instanceof Uint8Array
          ? input
          : new Uint8Array(input.buffer || input);
      return __ws_utf8_decode(bytes);
    }
  }
  globalThis.TextEncoder = TextEncoder;
  globalThis.TextDecoder = TextDecoder;

  class Buffer extends Uint8Array {
    toString(encoding) {
      const enc = String(encoding || "utf8").toLowerCase();
      if (enc === "base64") return __ws_bytes_to_b64(this);
      if (enc === "base64url") {
        return __ws_bytes_to_b64(this)
          .replace(/\+/g, "-")
          .replace(/\//g, "_")
          .replace(/=+$/g, "");
      }
      if (enc === "hex") return __ws_bytes_to_hex(this);
      if (enc === "latin1" || enc === "binary") {
        let out = "";
        for (let i = 0; i < this.length; i++) {
          out += String.fromCharCode(this[i]);
        }
        return out;
      }
      return __ws_utf8_decode(this);
    }
    static isBuffer(obj) {
      return obj instanceof Buffer;
    }
    static alloc(size, fill) {
      const b = new Buffer(Math.max(0, Number(size) || 0));
      if (fill !== undefined) {
        const fillVal = typeof fill === "number" ? fill & 0xff : 0;
        b.fill(fillVal);
      }
      return b;
    }
    static concat(list, totalLength) {
      let total = 0;
      for (let i = 0; i < list.length; i++) {
        total += list[i].length;
      }
      if (typeof totalLength === "number") total = totalLength;
      const out = new Buffer(total);
      let offset = 0;
      for (let i = 0; i < list.length && offset < total; i++) {
        const chunk = list[i];
        const copyLen = Math.min(chunk.length, total - offset);
        out.set(chunk.subarray(0, copyLen), offset);
        offset += copyLen;
      }
      return out;
    }
    static from(input, encoding) {
      if (input instanceof Buffer) {
        const copy = new Buffer(input.length);
        copy.set(input);
        return copy;
      }
      if (input instanceof Uint8Array || Array.isArray(input)) {
        const copy = new Buffer(input.length);
        for (let i = 0; i < input.length; i++) copy[i] = input[i] & 0xff;
        return copy;
      }
      if (input && input.byteLength !== undefined) {
        const view = new Uint8Array(input);
        const copy = new Buffer(view.length);
        copy.set(view);
        return copy;
      }
      const str = String(input === undefined || input === null ? "" : input);
      const enc = String(encoding || "utf8").toLowerCase();
      let bytes;
      if (enc === "base64" || enc === "base64url") {
        bytes = __ws_b64_to_bytes(str);
      } else if (enc === "hex") {
        bytes = __ws_hex_to_bytes(str);
      } else if (enc === "latin1" || enc === "binary") {
        bytes = new Uint8Array(str.length);
        for (let i = 0; i < str.length; i++) bytes[i] = str.charCodeAt(i) & 0xff;
      } else {
        bytes = __ws_utf8_encode(str);
      }
      const out = new Buffer(bytes.length);
      out.set(bytes);
      return out;
    }
  }
  globalThis.Buffer = Buffer;

  function __ws_make_response(parsed, requestedUrl) {
    const status = Number(parsed.statusCode || 0);
    const statusText = String(parsed.statusText || "");
    const bodyText = parsed.body === undefined || parsed.body === null ? "" : String(parsed.body);
    const respHeaders = new Headers(parsed.headers || {});
    const finalUrl = String(parsed.url || requestedUrl || "");
    const ok = status >= 200 && status < 300;
    const redirected = Boolean(finalUrl && requestedUrl && finalUrl !== requestedUrl);
    return {
      ok: ok,
      status: status,
      statusText: statusText,
      url: finalUrl,
      redirected: redirected,
      headers: respHeaders,
      text: function () {
        return Promise.resolve(bodyText);
      },
      json: function () {
        return new Promise(function (resolve, reject) {
          try {
            resolve(JSON.parse(bodyText));
          } catch (e) {
            reject(e);
          }
        });
      },
      arrayBuffer: function () {
        return Promise.resolve(__ws_utf8_encode(bodyText).buffer);
      },
      clone: function () {
        return __ws_make_response(parsed, requestedUrl);
      },
    };
  }

  const __ws_pending_fetches = Object.create(null);
  let __ws_fetch_seq = 1;
  globalThis.__ws_resolve_fetch = function (id, rawResp) {
    const entry = __ws_pending_fetches[id];
    if (!entry) return;
    delete __ws_pending_fetches[id];
    if (entry.signal && entry.signal.aborted) {
      entry.reject(entry.signal.reason || new Error("Aborted"));
      return;
    }
    try {
      const parsed = JSON.parse(rawResp);
      if (parsed && parsed.__error) {
        entry.reject(new Error(parsed.__error));
        return;
      }
      entry.resolve(__ws_make_response(parsed, entry.reqUrl));
    } catch (e) {
      entry.reject(e);
    }
  };

  globalThis.fetch = function (input, init) {
    return new Promise(function (resolve, reject) {
      try {
        const opts = init && typeof init === "object" ? init : {};
        if (opts.signal && opts.signal.aborted) {
          reject(opts.signal.reason || new Error("Aborted"));
          return;
        }
        const reqUrl =
          typeof input === "string"
            ? input
            : input && input.url
              ? String(input.url)
              : String(input || "");
        const method = String(opts.method || (input && input.method) || "GET").toUpperCase();
        const hdrObj = {};
        const hdrs = new Headers(opts.headers || (input && input.headers) || {});
        hdrs.forEach(function (val, key) {
          hdrObj[key] = val;
        });

        let bodyStr = "";
        const rawBody = opts.body;
        if (rawBody !== undefined && rawBody !== null) {
          if (typeof rawBody === "string") {
            bodyStr = rawBody;
          } else if (typeof FormData !== "undefined" && rawBody instanceof FormData) {
            bodyStr = rawBody._toUrlEncoded();
            if (!hdrs.has("content-type")) {
              hdrObj["content-type"] = "application/x-www-form-urlencoded;charset=UTF-8";
            }
          } else if (typeof URLSearchParams !== "undefined" && rawBody instanceof URLSearchParams) {
            bodyStr = rawBody.toString();
            if (!hdrs.has("content-type")) {
              hdrObj["content-type"] = "application/x-www-form-urlencoded;charset=UTF-8";
            }
          } else if (typeof rawBody === "object") {
            bodyStr = JSON.stringify(rawBody);
            if (!hdrs.has("content-type")) {
              hdrObj["content-type"] = "application/json";
            }
          } else {
            bodyStr = String(rawBody);
          }
        }

        const followRedirects = opts.redirect !== "manual";
        if (typeof __ext_http_start === "function") {
          const reqId = __ws_fetch_seq++;
          __ws_pending_fetches[reqId] = {
            resolve: resolve,
            reject: reject,
            reqUrl: reqUrl,
            signal: opts.signal || null,
          };
          if (opts.signal && typeof opts.signal.addEventListener === "function") {
            opts.signal.addEventListener("abort", function () {
              const pending = __ws_pending_fetches[reqId];
              if (pending) {
                delete __ws_pending_fetches[reqId];
                pending.reject(opts.signal.reason || new Error("Aborted"));
              }
            });
          }
          __ext_http_start(
            reqId,
            method,
            reqUrl,
            JSON.stringify(hdrObj),
            bodyStr,
            followRedirects
          );
          return;
        }
        const rawResp = __ext_http_ex(
          method,
          reqUrl,
          JSON.stringify(hdrObj),
          bodyStr,
          followRedirects
        );
        const parsed = JSON.parse(rawResp);
        if (parsed && parsed.__error) {
          reject(new Error(parsed.__error));
          return;
        }
        resolve(__ws_make_response(parsed, reqUrl));
      } catch (e) {
        reject(e);
      }
    });
  };

  // --- Cheerio DOM shim over Rust html5ever tree ---
  function __ws_escape_html(str) {
    return String(str)
      .replace(/&/g, "&amp;")
      .replace(/</g, "&lt;")
      .replace(/>/g, "&gt;");
  }
  function __ws_escape_attr(str) {
    return __ws_escape_html(str).replace(/"/g, "&quot;");
  }

  const VOID_TAGS = {
    area: 1,
    base: 1,
    br: 1,
    col: 1,
    embed: 1,
    hr: 1,
    img: 1,
    input: 1,
    link: 1,
    meta: 1,
    param: 1,
    source: 1,
    track: 1,
    wbr: 1,
  };

  function __ws_node_text(node) {
    if (!node) return "";
    if (node.type === "text") return node.data || "";
    const children = node.children || [];
    let out = "";
    for (let i = 0; i < children.length; i++) {
      out += __ws_node_text(children[i]);
    }
    return out;
  }

  function __ws_node_inner_html(node) {
    if (!node || !node.children) return "";
    let out = "";
    for (let i = 0; i < node.children.length; i++) {
      out += __ws_node_outer_html(node.children[i]);
    }
    return out;
  }

  function __ws_node_outer_html(node) {
    if (!node) return "";
    if (node.type === "text") return __ws_escape_html(node.data || "");
    if (node.type === "root") return __ws_node_inner_html(node);
    const tag = node.name || "div";
    let attrs = "";
    const attrObj = node.attribs || {};
    const keys = Object.keys(attrObj);
    for (let i = 0; i < keys.length; i++) {
      const k = keys[i];
      attrs += " " + k + '="' + __ws_escape_attr(attrObj[k]) + '"';
    }
    if (VOID_TAGS[tag]) {
      return "<" + tag + attrs + ">";
    }
    return "<" + tag + attrs + ">" + __ws_node_inner_html(node) + "</" + tag + ">";
  }

  function __ws_build_tree(html) {
    const raw = JSON.parse(__ext_dom_parse_tree(String(html || "")));
    if (!Array.isArray(raw) || raw.length === 0) {
      return {
        type: "root",
        name: "root",
        tagName: "root",
        attribs: {},
        children: [],
        childNodes: [],
        parent: null,
        parentNode: null,
        prev: null,
        previousSibling: null,
        next: null,
        nextSibling: null,
        firstChild: null,
        lastChild: null,
      };
    }
    const nodes = new Array(raw.length);
    for (let i = 0; i < raw.length; i++) {
      const r = raw[i];
      const t = r.t === 0 ? "root" : r.t === 1 ? "tag" : "text";
      nodes[i] = {
        type: t,
        name: t === "tag" ? r.n || "" : t === "root" ? "root" : undefined,
        tagName: t === "tag" ? r.n || "" : undefined,
        attribs: t === "tag" ? r.a || {} : undefined,
        data: t === "text" ? r.d || "" : undefined,
        children: t === "text" ? [] : [],
        childNodes: [],
        parent: null,
        parentNode: null,
        prev: null,
        previousSibling: null,
        next: null,
        nextSibling: null,
        firstChild: null,
        lastChild: null,
      };
    }
    for (let i = 0; i < raw.length; i++) {
      const r = raw[i];
      const parent = nodes[i];
      const childIds = r.c || [];
      if (childIds.length > 0) {
        const ch = new Array(childIds.length);
        for (let j = 0; j < childIds.length; j++) {
          const child = nodes[childIds[j]];
          ch[j] = child;
          child.parent = parent;
          child.parentNode = parent;
          if (j > 0) {
            child.prev = ch[j - 1];
            child.previousSibling = ch[j - 1];
            ch[j - 1].next = child;
            ch[j - 1].nextSibling = child;
          }
        }
        parent.children = ch;
        parent.childNodes = ch;
        parent.firstChild = ch[0];
        parent.lastChild = ch[ch.length - 1];
      }
    }
    return nodes[0];
  }

  // Split selector by delimiter at top nesting level (respecting (), [], quotes)
  function __ws_split_top(str, delim) {
    const parts = [];
    let cur = "";
    let pDepth = 0;
    let bDepth = 0;
    let quote = "";
    for (let i = 0; i < str.length; i++) {
      const ch = str[i];
      if (quote) {
        cur += ch;
        if (ch === "\\" && i + 1 < str.length) {
          cur += str[++i];
        } else if (ch === quote) {
          quote = "";
        }
        continue;
      }
      if (ch === '"' || ch === "'") {
        quote = ch;
        cur += ch;
      } else if (ch === "(") {
        pDepth++;
        cur += ch;
      } else if (ch === ")") {
        if (pDepth > 0) pDepth--;
        cur += ch;
      } else if (ch === "[") {
        bDepth++;
        cur += ch;
      } else if (ch === "]") {
        if (bDepth > 0) bDepth--;
        cur += ch;
      } else if (ch === delim && pDepth === 0 && bDepth === 0) {
        if (cur.trim()) parts.push(cur.trim());
        cur = "";
      } else {
        cur += ch;
      }
    }
    if (cur.trim()) parts.push(cur.trim());
    return parts;
  }

  // Tokenize a single selector (no top-level comma) into [{ combinator, compound }]
  function __ws_tokenize_selector(sel) {
    const tokens = [];
    let comb = "";
    let cur = "";
    let pDepth = 0;
    let bDepth = 0;
    let quote = "";
    let i = 0;
    const s = sel.trim();
    while (i < s.length) {
      const ch = s[i];
      if (quote) {
        cur += ch;
        if (ch === "\\" && i + 1 < s.length) cur += s[++i];
        else if (ch === quote) quote = "";
        i++;
        continue;
      }
      if (ch === '"' || ch === "'") {
        quote = ch;
        cur += ch;
        i++;
        continue;
      }
      if (ch === "(") {
        pDepth++;
        cur += ch;
        i++;
        continue;
      }
      if (ch === ")") {
        if (pDepth > 0) pDepth--;
        cur += ch;
        i++;
        continue;
      }
      if (ch === "[") {
        bDepth++;
        cur += ch;
        i++;
        continue;
      }
      if (ch === "]") {
        if (bDepth > 0) bDepth--;
        cur += ch;
        i++;
        continue;
      }
      if (pDepth === 0 && bDepth === 0) {
        if (ch === ">" || ch === "+" || ch === "~") {
          if (cur) {
            tokens.push({ comb: comb, simple: cur });
            cur = "";
          }
          comb = ch;
          i++;
          while (i < s.length && /\s/.test(s[i])) i++;
          continue;
        }
        if (/\s/.test(ch)) {
          if (cur) {
            tokens.push({ comb: comb, simple: cur });
            cur = "";
            comb = " ";
          }
          while (i < s.length && /\s/.test(s[i])) i++;
          continue;
        }
      }
      cur += ch;
      i++;
    }
    if (cur) {
      tokens.push({ comb: comb, simple: cur });
    }
    return tokens;
  }

  function __ws_unquote(raw) {
    const s = String(raw || "").trim();
    if (
      s.length >= 2 &&
      ((s[0] === '"' && s[s.length - 1] === '"') ||
        (s[0] === "'" && s[s.length - 1] === "'"))
    ) {
      return s.slice(1, -1).replace(/\\(.)/g, "$1");
    }
    return s;
  }

  function __ws_parse_compound(compound) {
    const spec = {
      tag: null,
      ids: [],
      classes: [],
      attrs: [],
      pseudos: [],
    };
    let i = 0;
    const s = compound;
    while (i < s.length) {
      const ch = s[i];
      if (ch === "*") {
        spec.tag = "*";
        i++;
      } else if (ch === "#") {
        i++;
        let val = "";
        while (i < s.length && /[a-zA-Z0-9_-]/.test(s[i])) val += s[i++];
        if (val) spec.ids.push(val);
      } else if (ch === ".") {
        i++;
        let val = "";
        while (i < s.length && /[a-zA-Z0-9_-]/.test(s[i])) val += s[i++];
        if (val) spec.classes.push(val);
      } else if (ch === "[") {
        i++;
        let inner = "";
        let q = "";
        while (i < s.length) {
          const c = s[i++];
          if (q) {
            inner += c;
            if (c === "\\" && i < s.length) inner += s[i++];
            else if (c === q) q = "";
          } else if (c === '"' || c === "'") {
            q = c;
            inner += c;
          } else if (c === "]") {
            break;
          } else {
            inner += c;
          }
        }
        const m = /^([^\s=~|^$*]+)\s*(?:([~|^$*]?=)\s*([\s\S]*))?$/.exec(inner.trim());
        if (m) {
          let rawVal = m[3] !== undefined ? m[3].trim() : null;
          let ci = false;
          if (rawVal !== null) {
            const flagMatch = /([\s\S]*?)\s+([iIsS])$/.exec(rawVal);
            if (flagMatch && (flagMatch[1].endsWith('"') || flagMatch[1].endsWith("'"))) {
              rawVal = flagMatch[1];
              ci = flagMatch[2].toLowerCase() === "i";
            }
          }
          spec.attrs.push({
            name: m[1].toLowerCase(),
            op: m[2] || null,
            val: rawVal !== null ? __ws_unquote(rawVal) : null,
            ci: ci,
          });
        }
      } else if (ch === ":") {
        i++;
        if (s[i] === ":") i++;
        let name = "";
        while (i < s.length && /[a-zA-Z0-9_-]/.test(s[i])) name += s[i++];
        let arg = null;
        if (s[i] === "(") {
          i++;
          let depth = 1;
          let q = "";
          arg = "";
          while (i < s.length && depth > 0) {
            const c = s[i++];
            if (q) {
              arg += c;
              if (c === "\\" && i < s.length) arg += s[i++];
              else if (c === q) q = "";
            } else if (c === '"' || c === "'") {
              q = c;
              arg += c;
            } else if (c === "(") {
              depth++;
              arg += c;
            } else if (c === ")") {
              depth--;
              if (depth > 0) arg += c;
            } else {
              arg += c;
            }
          }
        }
        spec.pseudos.push({ name: name.toLowerCase(), arg: arg });
      } else {
        let tag = "";
        while (i < s.length && /[a-zA-Z0-9_-]/.test(s[i])) tag += s[i++];
        if (tag) spec.tag = tag.toLowerCase();
        else i++;
      }
    }
    return spec;
  }

  function __ws_element_siblings(el) {
    const parent = el.parent;
    if (!parent || !parent.children) return [el];
    const out = [];
    for (let i = 0; i < parent.children.length; i++) {
      if (parent.children[i].type === "tag") out.push(parent.children[i]);
    }
    return out;
  }

  function __ws_matches_nth(index1, expr) {
    const e = String(expr || "").trim().toLowerCase();
    if (e === "odd") return index1 % 2 === 1;
    if (e === "even") return index1 % 2 === 0;
    if (/^-?\d+$/.test(e)) return index1 === parseInt(e, 10);
    const m = /^([+-]?\d*)n(?:\s*([+-])\s*(\d+))?$/.exec(e);
    if (!m) return false;
    const a = m[1] === "" || m[1] === "+" ? 1 : m[1] === "-" ? -1 : parseInt(m[1], 10);
    const b = m[3] ? (m[2] === "-" ? -parseInt(m[3], 10) : parseInt(m[3], 10)) : 0;
    if (a === 0) return index1 === b;
    const diff = index1 - b;
    return diff % a === 0 && diff / a >= 0;
  }

  function __ws_matches_compound(el, spec) {
    if (!el || el.type !== "tag") return false;
    if (spec.tag && spec.tag !== "*" && el.name !== spec.tag) return false;
    const attrs = el.attribs || {};
    if (spec.ids.length > 0) {
      const id = attrs.id || "";
      for (let i = 0; i < spec.ids.length; i++) {
        if (id !== spec.ids[i]) return false;
      }
    }
    if (spec.classes.length > 0) {
      const clsList = (attrs.class || "").split(/\s+/).filter(Boolean);
      for (let i = 0; i < spec.classes.length; i++) {
        if (clsList.indexOf(spec.classes[i]) === -1) return false;
      }
    }
    for (let i = 0; i < spec.attrs.length; i++) {
      const a = spec.attrs[i];
      const hasAttr = Object.prototype.hasOwnProperty.call(attrs, a.name);
      if (!a.op) {
        if (!hasAttr) return false;
        continue;
      }
      if (!hasAttr) return false;
      const actual = a.ci ? String(attrs[a.name]).toLowerCase() : String(attrs[a.name]);
      const expected = a.ci ? String(a.val).toLowerCase() : String(a.val);
      if (a.op === "=" && actual !== expected) return false;
      if (a.op === "*=" && actual.indexOf(expected) === -1) return false;
      if (a.op === "^=" && actual.indexOf(expected) !== 0) return false;
      if (a.op === "$=" && !actual.endsWith(expected)) return false;
      if (a.op === "~=" && actual.split(/\s+/).indexOf(expected) === -1) return false;
      if (a.op === "|=" && actual !== expected && actual.indexOf(expected + "-") !== 0)
        return false;
    }
    for (let i = 0; i < spec.pseudos.length; i++) {
      const p = spec.pseudos[i];
      if (p.name === "contains") {
        const needle = __ws_unquote(p.arg || "");
        if (__ws_node_text(el).indexOf(needle) === -1) return false;
      } else if (p.name === "first-child") {
        const sibs = __ws_element_siblings(el);
        if (sibs[0] !== el) return false;
      } else if (p.name === "last-child") {
        const sibs = __ws_element_siblings(el);
        if (sibs[sibs.length - 1] !== el) return false;
      } else if (p.name === "nth-child") {
        const sibs = __ws_element_siblings(el);
        const idx1 = sibs.indexOf(el) + 1;
        if (!__ws_matches_nth(idx1, p.arg)) return false;
      } else if (p.name === "first-of-type") {
        const sibs = __ws_element_siblings(el).filter((s) => s.name === el.name);
        if (sibs[0] !== el) return false;
      } else if (p.name === "last-of-type") {
        const sibs = __ws_element_siblings(el).filter((s) => s.name === el.name);
        if (sibs[sibs.length - 1] !== el) return false;
      } else if (p.name === "empty") {
        if ((el.children || []).length > 0) return false;
      } else if (p.name === "not") {
        if (__ws_matches_selector(el, p.arg || "")) return false;
      } else if (p.name === "has") {
        if (__ws_query_nodes([el], p.arg || "", false).length === 0) return false;
      } else if (
        p.name === "first" ||
        p.name === "last" ||
        p.name === "eq" ||
        p.name === "gt" ||
        p.name === "lt" ||
        p.name === "even" ||
        p.name === "odd"
      ) {
        // Handled at collection level in __ws_query_single_chain
      }
    }
    return true;
  }

  function __ws_collect_descendants(roots, includeSelf) {
    const out = [];
    const seen = new Set();
    function walk(node, skipSelf) {
      if (!node) return;
      if (!skipSelf && node.type === "tag" && !seen.has(node)) {
        seen.add(node);
        out.push(node);
      }
      const ch = node.children || [];
      for (let i = 0; i < ch.length; i++) {
        walk(ch[i], false);
      }
    }
    for (let i = 0; i < roots.length; i++) {
      walk(roots[i], !includeSelf);
    }
    return out;
  }

  function __ws_apply_positional(nodes, pseudos) {
    let cur = nodes;
    for (let i = 0; i < pseudos.length; i++) {
      const p = pseudos[i];
      if (p.name === "first") cur = cur.length > 0 ? [cur[0]] : [];
      else if (p.name === "last") cur = cur.length > 0 ? [cur[cur.length - 1]] : [];
      else if (p.name === "eq") {
        const n = parseInt(p.arg, 10);
        const idx = n < 0 ? cur.length + n : n;
        cur = idx >= 0 && idx < cur.length ? [cur[idx]] : [];
      } else if (p.name === "gt") {
        const n = parseInt(p.arg, 10);
        cur = cur.slice(n + 1);
      } else if (p.name === "lt") {
        const n = parseInt(p.arg, 10);
        cur = cur.slice(0, Math.max(0, n));
      } else if (p.name === "even") {
        cur = cur.filter((_, idx) => idx % 2 === 0);
      } else if (p.name === "odd") {
        cur = cur.filter((_, idx) => idx % 2 === 1);
      }
    }
    return cur;
  }

  function __ws_query_single_chain(roots, chainStr, includeSelf) {
    const tokens = __ws_tokenize_selector(chainStr);
    if (tokens.length === 0) return [];
    let current = [];
    for (let t = 0; t < tokens.length; t++) {
      const tok = tokens[t];
      const spec = __ws_parse_compound(tok.simple);
      let candidates;
      if (t === 0) {
        candidates = __ws_collect_descendants(roots, includeSelf);
      } else if (tok.comb === ">") {
        candidates = [];
        const seen = new Set();
        for (let i = 0; i < current.length; i++) {
          const ch = current[i].children || [];
          for (let j = 0; j < ch.length; j++) {
            if (ch[j].type === "tag" && !seen.has(ch[j])) {
              seen.add(ch[j]);
              candidates.push(ch[j]);
            }
          }
        }
      } else if (tok.comb === "+") {
        candidates = [];
        const seen = new Set();
        for (let i = 0; i < current.length; i++) {
          let sib = current[i].next;
          while (sib && sib.type !== "tag") sib = sib.next;
          if (sib && !seen.has(sib)) {
            seen.add(sib);
            candidates.push(sib);
          }
        }
      } else if (tok.comb === "~") {
        candidates = [];
        const seen = new Set();
        for (let i = 0; i < current.length; i++) {
          let sib = current[i].next;
          while (sib) {
            if (sib.type === "tag" && !seen.has(sib)) {
              seen.add(sib);
              candidates.push(sib);
            }
            sib = sib.next;
          }
        }
      } else {
        candidates = __ws_collect_descendants(current, false);
      }
      const matched = candidates.filter((el) => __ws_matches_compound(el, spec));
      current = __ws_apply_positional(matched, spec.pseudos);
      if (current.length === 0) break;
    }
    return current;
  }

  function __ws_query_nodes(roots, selector, includeSelf) {
    if (!selector) return [];
    const groups = __ws_split_top(String(selector), ",");
    const out = [];
    const seen = new Set();
    for (let g = 0; g < groups.length; g++) {
      const hits = __ws_query_single_chain(roots, groups[g], includeSelf);
      for (let i = 0; i < hits.length; i++) {
        if (!seen.has(hits[i])) {
          seen.add(hits[i]);
          out.push(hits[i]);
        }
      }
    }
    return out;
  }

  function __ws_matches_selector(el, selector) {
    if (!el || el.type !== "tag" || !selector) return false;
    const groups = __ws_split_top(String(selector), ",");
    for (let g = 0; g < groups.length; g++) {
      const tokens = __ws_tokenize_selector(groups[g]);
      if (tokens.length === 0) continue;
      function matchAt(node, idx) {
        const spec = __ws_parse_compound(tokens[idx].simple);
        if (!__ws_matches_compound(node, spec)) return false;
        if (idx === 0) return true;
        const comb = tokens[idx].comb;
        if (comb === ">") {
          return node.parent && node.parent.type === "tag"
            ? matchAt(node.parent, idx - 1)
            : false;
        }
        if (comb === "+") {
          let prev = node.prev;
          while (prev && prev.type !== "tag") prev = prev.prev;
          return prev ? matchAt(prev, idx - 1) : false;
        }
        if (comb === "~") {
          let prev = node.prev;
          while (prev) {
            if (prev.type === "tag" && matchAt(prev, idx - 1)) return true;
            prev = prev.prev;
          }
          return false;
        }
        let anc = node.parent;
        while (anc && anc.type === "tag") {
          if (matchAt(anc, idx - 1)) return true;
          anc = anc.parent;
        }
        return false;
      }
      if (matchAt(el, tokens.length - 1)) return true;
    }
    return false;
  }

  function __ws_wrap_cheerio(nodes, prevObject, rootDoc) {
    const arr = Array.isArray(nodes) ? nodes : nodes ? [nodes] : [];
    const obj = {
      length: arr.length,
      _prev: prevObject || null,
      _root: rootDoc || null,
    };
    for (let i = 0; i < arr.length; i++) obj[i] = arr[i];

    const wrap = (nextNodes) => __ws_wrap_cheerio(nextNodes, obj, rootDoc);

    obj[Symbol.iterator] = function () {
      return arr[Symbol.iterator]();
    };
    obj.get = function (i) {
      if (i === undefined) return arr.slice();
      const idx = i < 0 ? arr.length + i : i;
      return arr[idx];
    };
    obj.toArray = function () {
      return arr.slice();
    };
    obj.find = function (sel) {
      return wrap(__ws_query_nodes(arr, sel, false));
    };
    obj.children = function (sel) {
      const out = [];
      for (let i = 0; i < arr.length; i++) {
        const ch = arr[i].children || [];
        for (let j = 0; j < ch.length; j++) {
          if (ch[j].type === "tag") {
            if (!sel || __ws_matches_selector(ch[j], sel)) out.push(ch[j]);
          }
        }
      }
      return wrap(out);
    };
    obj.contents = function () {
      const out = [];
      for (let i = 0; i < arr.length; i++) {
        const ch = arr[i].children || [];
        for (let j = 0; j < ch.length; j++) out.push(ch[j]);
      }
      return wrap(out);
    };
    obj.parent = function (sel) {
      const out = [];
      const seen = new Set();
      for (let i = 0; i < arr.length; i++) {
        const p = arr[i].parent;
        if (p && p.type === "tag" && !seen.has(p)) {
          if (!sel || __ws_matches_selector(p, sel)) {
            seen.add(p);
            out.push(p);
          }
        }
      }
      return wrap(out);
    };
    obj.parents = function (sel) {
      const out = [];
      const seen = new Set();
      for (let i = 0; i < arr.length; i++) {
        let p = arr[i].parent;
        while (p && p.type === "tag") {
          if (!seen.has(p) && (!sel || __ws_matches_selector(p, sel))) {
            seen.add(p);
            out.push(p);
          }
          p = p.parent;
        }
      }
      return wrap(out);
    };
    obj.closest = function (sel) {
      const out = [];
      const seen = new Set();
      for (let i = 0; i < arr.length; i++) {
        let cur = arr[i];
        while (cur && cur.type === "tag") {
          if (__ws_matches_selector(cur, sel)) {
            if (!seen.has(cur)) {
              seen.add(cur);
              out.push(cur);
            }
            break;
          }
          cur = cur.parent;
        }
      }
      return wrap(out);
    };
    obj.next = function (sel) {
      const out = [];
      for (let i = 0; i < arr.length; i++) {
        let s = arr[i].next;
        while (s && s.type !== "tag") s = s.next;
        if (s && (!sel || __ws_matches_selector(s, sel))) out.push(s);
      }
      return wrap(out);
    };
    obj.nextAll = function (sel) {
      const out = [];
      const seen = new Set();
      for (let i = 0; i < arr.length; i++) {
        let s = arr[i].next;
        while (s) {
          if (s.type === "tag" && !seen.has(s) && (!sel || __ws_matches_selector(s, sel))) {
            seen.add(s);
            out.push(s);
          }
          s = s.next;
        }
      }
      return wrap(out);
    };
    obj.prev = function (sel) {
      const out = [];
      for (let i = 0; i < arr.length; i++) {
        let s = arr[i].prev;
        while (s && s.type !== "tag") s = s.prev;
        if (s && (!sel || __ws_matches_selector(s, sel))) out.push(s);
      }
      return wrap(out);
    };
    obj.prevAll = function (sel) {
      const out = [];
      const seen = new Set();
      for (let i = 0; i < arr.length; i++) {
        let s = arr[i].prev;
        while (s) {
          if (s.type === "tag" && !seen.has(s) && (!sel || __ws_matches_selector(s, sel))) {
            seen.add(s);
            out.push(s);
          }
          s = s.prev;
        }
      }
      return wrap(out);
    };
    obj.siblings = function (sel) {
      const out = [];
      const seen = new Set();
      for (let i = 0; i < arr.length; i++) {
        const el = arr[i];
        const sibs = __ws_element_siblings(el);
        for (let j = 0; j < sibs.length; j++) {
          const s = sibs[j];
          if (s !== el && !seen.has(s) && (!sel || __ws_matches_selector(s, sel))) {
            seen.add(s);
            out.push(s);
          }
        }
      }
      return wrap(out);
    };
    obj.first = function () {
      return wrap(arr.length > 0 ? [arr[0]] : []);
    };
    obj.last = function () {
      return wrap(arr.length > 0 ? [arr[arr.length - 1]] : []);
    };
    obj.eq = function (i) {
      const idx = i < 0 ? arr.length + i : i;
      return wrap(idx >= 0 && idx < arr.length ? [arr[idx]] : []);
    };
    obj.slice = function (start, end) {
      return wrap(arr.slice(start, end));
    };
    obj.filter = function (pred) {
      if (typeof pred === "function") {
        return wrap(arr.filter((el, i) => pred.call(el, i, el)));
      }
      return wrap(arr.filter((el) => __ws_matches_selector(el, pred)));
    };
    obj.not = function (pred) {
      if (typeof pred === "function") {
        return wrap(arr.filter((el, i) => !pred.call(el, i, el)));
      }
      return wrap(arr.filter((el) => !__ws_matches_selector(el, pred)));
    };
    obj.has = function (sel) {
      return wrap(arr.filter((el) => __ws_query_nodes([el], sel, false).length > 0));
    };
    obj.is = function (sel) {
      if (typeof sel === "function") {
        return arr.some((el, i) => sel.call(el, i, el));
      }
      return arr.some((el) => __ws_matches_selector(el, sel));
    };
    obj.each = function (cb) {
      for (let i = 0; i < arr.length; i++) {
        if (cb.call(arr[i], i, arr[i]) === false) break;
      }
      return obj;
    };
    obj.map = function (cb) {
      const out = [];
      for (let i = 0; i < arr.length; i++) {
        const res = cb.call(arr[i], i, arr[i]);
        if (res === null || res === undefined) continue;
        if (Array.isArray(res)) {
          for (let j = 0; j < res.length; j++) {
            if (res[j] !== null && res[j] !== undefined) out.push(res[j]);
          }
        } else {
          out.push(res);
        }
      }
      return __ws_wrap_cheerio(out, obj, rootDoc);
    };
    obj.attr = function (name, val) {
      if (arguments.length === 0) return arr[0] && arr[0].attribs ? Object.assign({}, arr[0].attribs) : undefined;
      if (arguments.length === 2) {
        const k = String(name).toLowerCase();
        for (let i = 0; i < arr.length; i++) {
          if (arr[i].type === "tag") {
            arr[i].attribs = arr[i].attribs || {};
            if (val === null || val === undefined) delete arr[i].attribs[k];
            else arr[i].attribs[k] = String(val);
          }
        }
        return obj;
      }
      if (!arr[0] || !arr[0].attribs) return undefined;
      const k = String(name).toLowerCase();
      return Object.prototype.hasOwnProperty.call(arr[0].attribs, k)
        ? arr[0].attribs[k]
        : undefined;
    };
    obj.prop = function (name) {
      if (!arr[0]) return undefined;
      if (name === "tagName") return arr[0].tagName ? arr[0].tagName.toUpperCase() : undefined;
      if (name === "outerHTML") return __ws_node_outer_html(arr[0]);
      if (name === "innerHTML") return __ws_node_inner_html(arr[0]);
      return obj.attr(name);
    };
    obj.data = function (name) {
      if (!arr[0] || !arr[0].attribs) return name === undefined ? {} : undefined;
      const attrs = arr[0].attribs;
      if (name === undefined) {
        const out = {};
        const keys = Object.keys(attrs);
        for (let i = 0; i < keys.length; i++) {
          if (keys[i].indexOf("data-") === 0) {
            const camel = keys[i]
              .slice(5)
              .replace(/-([a-z])/g, (_, c) => c.toUpperCase());
            out[camel] = attrs[keys[i]];
          }
        }
        return out;
      }
      const kebab = "data-" + String(name).replace(/([A-Z])/g, "-$1").toLowerCase();
      return Object.prototype.hasOwnProperty.call(attrs, kebab) ? attrs[kebab] : undefined;
    };
    obj.hasClass = function (cls) {
      const target = String(cls || "").trim();
      for (let i = 0; i < arr.length; i++) {
        const list = ((arr[i].attribs && arr[i].attribs.class) || "").split(/\s+/);
        if (list.indexOf(target) !== -1) return true;
      }
      return false;
    };
    obj.text = function () {
      let out = "";
      for (let i = 0; i < arr.length; i++) out += __ws_node_text(arr[i]);
      return out;
    };
    obj.html = function () {
      if (arr.length === 0) return null;
      return __ws_node_inner_html(arr[0]);
    };
    obj.val = function () {
      if (!arr[0]) return undefined;
      if (arr[0].name === "textarea") return __ws_node_text(arr[0]);
      return obj.attr("value");
    };
    obj.remove = function () {
      for (let i = 0; i < arr.length; i++) {
        const el = arr[i];
        const p = el.parent;
        if (!p || !p.children) continue;
        const idx = p.children.indexOf(el);
        if (idx === -1) continue;
        if (el.prev) el.prev.next = el.next;
        if (el.prev) el.prev.nextSibling = el.next;
        if (el.next) el.next.prev = el.prev;
        if (el.next) el.next.previousSibling = el.prev;
        p.children.splice(idx, 1);
        p.firstChild = p.children[0] || null;
        p.lastChild = p.children[p.children.length - 1] || null;
        el.parent = null;
        el.parentNode = null;
      }
      return obj;
    };
    obj.clone = function () {
      return wrap(arr.slice());
    };
    obj.end = function () {
      return obj._prev || wrap([]);
    };
    obj.add = function (sel) {
      const extra =
        typeof sel === "string"
          ? rootDoc
            ? __ws_query_nodes([rootDoc], sel, false)
            : []
          : sel && sel.type
            ? [sel]
            : [];
      const out = arr.slice();
      for (let i = 0; i < extra.length; i++) {
        if (out.indexOf(extra[i]) === -1) out.push(extra[i]);
      }
      return wrap(out);
    };
    return obj;
  }

  const __ws_cheerio = {
    load: function (html) {
      const rootDoc = __ws_build_tree(html);
      const $ = function (selector, context) {
        if (!selector) return __ws_wrap_cheerio([], null, rootDoc);
        if (typeof selector === "string") {
          const trimmed = selector.trim();
          if (trimmed.startsWith("<")) {
            const fragRoot = __ws_build_tree(trimmed);
            const body = __ws_query_nodes([fragRoot], "body", false);
            const nodes =
              body.length > 0
                ? (body[0].children || []).filter((c) => c.type === "tag")
                : (fragRoot.children || []).filter((c) => c.type === "tag");
            return __ws_wrap_cheerio(nodes, null, fragRoot);
          }
          let roots = [rootDoc];
          if (context) {
            if (typeof context === "string") {
              roots = __ws_query_nodes([rootDoc], context, false);
            } else if (context.type) {
              roots = [context];
            } else if (typeof context.length === "number") {
              roots = [];
              for (let i = 0; i < context.length; i++) roots.push(context[i]);
            }
          }
          return __ws_wrap_cheerio(__ws_query_nodes(roots, trimmed, false), null, rootDoc);
        }
        if (selector.type) {
          return __ws_wrap_cheerio([selector], null, rootDoc);
        }
        if (typeof selector.get === "function" && typeof selector.find === "function") {
          return selector;
        }
        if (Array.isArray(selector)) {
          return __ws_wrap_cheerio(selector, null, rootDoc);
        }
        return __ws_wrap_cheerio([], null, rootDoc);
      };
      $.html = function (target) {
        if (target === undefined) return __ws_node_outer_html(rootDoc);
        if (typeof target === "string") {
          return __ws_node_outer_html(__ws_query_nodes([rootDoc], target, false)[0]);
        }
        if (target && target.type) return __ws_node_outer_html(target);
        if (target && target[0]) return __ws_node_outer_html(target[0]);
        return "";
      };
      $.text = function (target) {
        if (target === undefined) return __ws_node_text(rootDoc);
        if (target && target.type) return __ws_node_text(target);
        if (target && typeof target.text === "function") return target.text();
        return "";
      };
      $.root = function () {
        return __ws_wrap_cheerio([rootDoc], null, rootDoc);
      };
      return $;
    },
  };

  // --- axios shim over fetch ---
  function __ws_axios_request(configOrUrl, maybeConfig) {
    const cfg =
      typeof configOrUrl === "string"
        ? Object.assign({}, maybeConfig || {}, { url: configOrUrl })
        : Object.assign({}, configOrUrl || {});
    let url = String(cfg.url || "");
    if (cfg.baseURL && !/^[a-zA-Z][a-zA-Z0-9+.-]*:/.test(url)) {
      url =
        String(cfg.baseURL).replace(/\/+$/, "") +
        "/" +
        url.replace(/^\/+/, "");
    }
    if (cfg.params && typeof cfg.params === "object") {
      const sp = new URLSearchParams();
      const keys = Object.keys(cfg.params);
      for (let i = 0; i < keys.length; i++) {
        const v = cfg.params[keys[i]];
        if (v !== undefined && v !== null) sp.append(keys[i], String(v));
      }
      const qs = sp.toString();
      if (qs) url += (url.indexOf("?") === -1 ? "?" : "&") + qs;
    }
    const init = {
      method: String(cfg.method || "GET").toUpperCase(),
      headers: cfg.headers || {},
      body: cfg.data,
      redirect: cfg.maxRedirects === 0 ? "manual" : "follow",
    };
    return globalThis.fetch(url, init).then(function (resp) {
      return resp.text().then(function (text) {
        let data = text;
        if (cfg.responseType !== "text") {
          try {
            data = JSON.parse(text);
          } catch (_) {}
        }
        const headersObj = {};
        resp.headers.forEach(function (v, k) {
          headersObj[k] = v;
        });
        const out = {
          data: data,
          status: resp.status,
          statusText: resp.statusText,
          headers: headersObj,
          config: cfg,
          request: { responseURL: resp.url },
        };
        const validateStatus =
          typeof cfg.validateStatus === "function"
            ? cfg.validateStatus
            : function (s) {
                return s >= 200 && s < 300;
              };
        if (!validateStatus(resp.status)) {
          const err = new Error("Request failed with status code " + resp.status);
          err.response = out;
          throw err;
        }
        return out;
      });
    });
  }
  __ws_axios_request.request = __ws_axios_request;
  __ws_axios_request.get = function (url, cfg) {
    return __ws_axios_request(Object.assign({}, cfg || {}, { method: "GET", url: url }));
  };
  __ws_axios_request.head = function (url, cfg) {
    return __ws_axios_request(Object.assign({}, cfg || {}, { method: "HEAD", url: url }));
  };
  __ws_axios_request.delete = function (url, cfg) {
    return __ws_axios_request(Object.assign({}, cfg || {}, { method: "DELETE", url: url }));
  };
  __ws_axios_request.post = function (url, data, cfg) {
    return __ws_axios_request(
      Object.assign({}, cfg || {}, { method: "POST", url: url, data: data })
    );
  };
  __ws_axios_request.put = function (url, data, cfg) {
    return __ws_axios_request(
      Object.assign({}, cfg || {}, { method: "PUT", url: url, data: data })
    );
  };
  __ws_axios_request.create = function (defaults) {
    const base = defaults || {};
    const inst = function (c) {
      return __ws_axios_request(
        Object.assign({}, base, c || {}, {
          headers: Object.assign({}, base.headers || {}, (c && c.headers) || {}),
        })
      );
    };
    inst.request = inst;
    inst.get = (u, c) => inst(Object.assign({}, c || {}, { method: "GET", url: u }));
    inst.head = (u, c) => inst(Object.assign({}, c || {}, { method: "HEAD", url: u }));
    inst.post = (u, d, c) =>
      inst(Object.assign({}, c || {}, { method: "POST", url: u, data: d }));
    inst.put = (u, d, c) =>
      inst(Object.assign({}, c || {}, { method: "PUT", url: u, data: d }));
    inst.create = __ws_axios_request.create;
    return inst;
  };
  __ws_axios_request.default = __ws_axios_request;

  // --- crypto-js shim over Rust native binary crypto ---
  function __ws_bytes_to_words(bytes) {
    const words = [];
    for (let i = 0; i < bytes.length; i++) {
      words[i >>> 2] |= (bytes[i] & 0xff) << (24 - (i % 4) * 8);
    }
    return words;
  }
  function __ws_words_to_bytes(words, sigBytes) {
    const len = sigBytes !== undefined ? sigBytes : (words ? words.length * 4 : 0);
    const out = new Uint8Array(Math.max(0, len));
    if (!words) return out;
    for (let i = 0; i < out.length; i++) {
      out[i] = ((words[i >>> 2] || 0) >>> (24 - (i % 4) * 8)) & 0xff;
    }
    return out;
  }
  function __ws_latin1_to_bytes(str) {
    const s = String(str === undefined || str === null ? "" : str);
    const out = new Uint8Array(s.length);
    for (let i = 0; i < s.length; i++) {
      out[i] = s.charCodeAt(i) & 0xff;
    }
    return out;
  }
  function __ws_bytes_to_latin1(bytes) {
    let out = "";
    for (let i = 0; i < bytes.length; i++) {
      out += String.fromCharCode(bytes[i]);
    }
    return out;
  }
  function __ws_make_word_array(words, sigBytes) {
    let w;
    let sb;
    if (words instanceof Uint8Array) {
      w = __ws_bytes_to_words(words);
      sb = sigBytes !== undefined ? sigBytes : words.length;
    } else if (Array.isArray(words)) {
      w = words.slice();
      sb = sigBytes !== undefined ? sigBytes : w.length * 4;
    } else {
      w = [];
      sb = 0;
    }
    return {
      words: w,
      sigBytes: sb,
      clamp: function () {
        if (this.sigBytes >= 0) {
          this.words[this.sigBytes >>> 2] &= 0xffffffff << (32 - (this.sigBytes % 4) * 8);
          this.words.length = Math.ceil(this.sigBytes / 4);
        }
      },
      clone: function () {
        return __ws_make_word_array(this.words.slice(), this.sigBytes);
      },
      concat: function (that) {
        const a = __ws_words_to_bytes(this.words, this.sigBytes);
        const b =
          that && Array.isArray(that.words)
            ? __ws_words_to_bytes(that.words, that.sigBytes)
            : new Uint8Array(0);
        const merged = new Uint8Array(a.length + b.length);
        merged.set(a, 0);
        merged.set(b, a.length);
        this.words = __ws_bytes_to_words(merged);
        this.sigBytes = merged.length;
        return this;
      },
      toString: function (enc) {
        const encoder = enc && typeof enc.stringify === "function" ? enc : __ws_crypto_js.enc.Hex;
        return encoder.stringify(this);
      },
    };
  }
  function __ws_input_to_bytes(val) {
    if (val && Array.isArray(val.words)) {
      return __ws_words_to_bytes(val.words, val.sigBytes);
    }
    if (val instanceof Uint8Array) {
      return val;
    }
    return __ws_utf8_encode(String(val === undefined || val === null ? "" : val));
  }
  function __ws_zero_pad_bytes(bytes) {
    const rem = bytes.length % 16;
    const padLen = rem === 0 ? 16 : 16 - rem;
    const out = new Uint8Array(bytes.length + padLen);
    out.set(bytes, 0);
    return out;
  }
  function __ws_zero_unpad_bytes(bytes) {
    let end = bytes.length;
    while (end > 0 && bytes[end - 1] === 0) end--;
    return bytes.subarray(0, end);
  }
  const __ws_crypto_js = {
    lib: {
      WordArray: {
        create: function (words, sigBytes) {
          return __ws_make_word_array(words, sigBytes);
        },
        random: function (nBytes) {
          const n = Math.max(0, Number(nBytes) || 16);
          const bytes = new Uint8Array(n);
          for (let i = 0; i < n; i++) bytes[i] = Math.floor(Math.random() * 256);
          return __ws_make_word_array(bytes, n);
        },
      },
      CipherParams: {
        create: function (params) {
          const out = Object.assign({}, params || {});
          if (!Object.prototype.hasOwnProperty.call(out, "toString")) {
            out.toString = function (formatter) {
              if (formatter && typeof formatter.stringify === "function") {
                return formatter.stringify(this);
              }
              return this.ciphertext
                ? __ws_crypto_js.enc.Base64.stringify(this.ciphertext)
                : "";
            };
          }
          return out;
        },
      },
    },
    enc: {
      Utf8: {
        parse: function (s) {
          const b = __ws_utf8_encode(String(s === undefined || s === null ? "" : s));
          return __ws_make_word_array(b, b.length);
        },
        stringify: function (wa) {
          return __ws_utf8_decode(__ws_words_to_bytes(wa && wa.words, wa && wa.sigBytes));
        },
      },
      Latin1: {
        parse: function (s) {
          const b = __ws_latin1_to_bytes(s);
          return __ws_make_word_array(b, b.length);
        },
        stringify: function (wa) {
          return __ws_bytes_to_latin1(__ws_words_to_bytes(wa && wa.words, wa && wa.sigBytes));
        },
      },
      Hex: {
        parse: function (s) {
          const b = __ws_hex_to_bytes(String(s || ""));
          return __ws_make_word_array(b, b.length);
        },
        stringify: function (wa) {
          return __ws_bytes_to_hex(__ws_words_to_bytes(wa && wa.words, wa && wa.sigBytes));
        },
      },
      Base64: {
        parse: function (s) {
          const b = __ws_b64_to_bytes(String(s || ""));
          return __ws_make_word_array(b, b.length);
        },
        stringify: function (wa) {
          return __ws_bytes_to_b64(__ws_words_to_bytes(wa && wa.words, wa && wa.sigBytes));
        },
      },
    },
    format: {
      OpenSSL: {
        stringify: function (cp) {
          return cp && cp.ciphertext
            ? __ws_crypto_js.enc.Base64.stringify(cp.ciphertext)
            : "";
        },
        parse: function (str) {
          return __ws_crypto_js.lib.CipherParams.create({
            ciphertext: __ws_crypto_js.enc.Base64.parse(str),
          });
        },
      },
      Hex: {
        stringify: function (cp) {
          return cp && cp.ciphertext
            ? __ws_crypto_js.enc.Hex.stringify(cp.ciphertext)
            : "";
        },
        parse: function (str) {
          return __ws_crypto_js.lib.CipherParams.create({
            ciphertext: __ws_crypto_js.enc.Hex.parse(str),
          });
        },
      },
    },
    mode: { CBC: "CBC", ECB: "ECB" },
    pad: { Pkcs7: "Pkcs7", ZeroPadding: "ZeroPadding", NoPadding: "NoPadding" },
    MD5: function (msg) {
      if (typeof __ext_md5_hex === "function") {
        const hex = __ext_md5_hex(__ws_bytes_to_hex(__ws_input_to_bytes(msg)));
        return __ws_crypto_js.enc.Hex.parse(hex);
      }
      const s = msg && msg.words ? __ws_crypto_js.enc.Utf8.stringify(msg) : String(msg || "");
      return __ws_crypto_js.enc.Hex.parse(__ext_md5(s));
    },
    SHA256: function (msg) {
      if (typeof __ext_sha256_hex === "function") {
        const hex = __ext_sha256_hex(__ws_bytes_to_hex(__ws_input_to_bytes(msg)));
        return __ws_crypto_js.enc.Hex.parse(hex);
      }
      const s = msg && msg.words ? __ws_crypto_js.enc.Utf8.stringify(msg) : String(msg || "");
      return __ws_crypto_js.enc.Hex.parse(__ext_sha256(s));
    },
    HmacSHA256: function (msg, key) {
      if (typeof __ext_hmac_sha256_hex === "function") {
        const hex = __ext_hmac_sha256_hex(
          __ws_bytes_to_hex(__ws_input_to_bytes(key)),
          __ws_bytes_to_hex(__ws_input_to_bytes(msg))
        );
        return __ws_crypto_js.enc.Hex.parse(hex);
      }
      const ms = msg && msg.words ? __ws_crypto_js.enc.Utf8.stringify(msg) : String(msg || "");
      const ks = key && key.words ? __ws_crypto_js.enc.Utf8.stringify(key) : String(key || "");
      return __ws_crypto_js.enc.Hex.parse(__ext_hmac_sha256(ks, ms));
    },
    AES: {
      encrypt: function (msg, key, cfg) {
        if (typeof key === "string") {
          const ptStr = msg && msg.words ? __ws_crypto_js.enc.Utf8.stringify(msg) : String(msg || "");
          const ctB64 = __ext_aes_cj_enc(ptStr, key);
          return __ws_crypto_js.lib.CipherParams.create({
            ciphertext: __ws_crypto_js.enc.Base64.parse(ctB64),
            toString: function (fmt) {
              if (fmt && typeof fmt.stringify === "function") return fmt.stringify(this);
              return ctB64;
            },
          });
        }
        const mode = String((cfg && cfg.mode) || "CBC");
        const pad = String((cfg && cfg.padding) || "Pkcs7");
        const rawPt = __ws_input_to_bytes(msg);
        const ptBytes = pad === "ZeroPadding" ? __ws_zero_pad_bytes(rawPt) : rawPt;
        const nopad = pad === "NoPadding" || pad === "ZeroPadding";
        const keyHex = __ws_bytes_to_hex(__ws_input_to_bytes(key));
        const ivHex = cfg && cfg.iv ? __ws_bytes_to_hex(__ws_input_to_bytes(cfg.iv)) : "";
        const ctHex = __ext_aes_raw_enc(__ws_bytes_to_hex(ptBytes), keyHex, ivHex, mode, nopad);
        return __ws_crypto_js.lib.CipherParams.create({
          ciphertext: __ws_crypto_js.enc.Hex.parse(ctHex),
        });
      },
      decrypt: function (ct, key, cfg) {
        if (typeof key === "string") {
          const cStr =
            typeof ct === "string"
              ? ct
              : ct && ct.ciphertext && Array.isArray(ct.ciphertext.words)
                ? __ws_crypto_js.enc.Base64.stringify(ct.ciphertext)
                : ct && typeof ct.toString === "function"
                  ? ct.toString()
                  : String(ct || "");
          return __ws_crypto_js.enc.Utf8.parse(__ext_aes_cj_dec(cStr, key));
        }
        const ctWa =
          typeof ct === "string"
            ? __ws_crypto_js.enc.Base64.parse(ct)
            : ct && ct.ciphertext && Array.isArray(ct.ciphertext.words)
              ? ct.ciphertext
              : ct && Array.isArray(ct.words)
                ? ct
                : __ws_crypto_js.enc.Base64.parse(String(ct || ""));
        const mode = String((cfg && cfg.mode) || "CBC");
        const pad = String((cfg && cfg.padding) || "Pkcs7");
        const nopad = pad === "NoPadding" || pad === "ZeroPadding";
        const keyHex = __ws_bytes_to_hex(__ws_input_to_bytes(key));
        const ivHex = cfg && cfg.iv ? __ws_bytes_to_hex(__ws_input_to_bytes(cfg.iv)) : "";
        const ptHex = __ext_aes_raw_dec(
          __ws_crypto_js.enc.Hex.stringify(ctWa),
          keyHex,
          ivHex,
          mode,
          nopad
        );
        const ptBytes = __ws_hex_to_bytes(ptHex);
        const finalBytes = pad === "ZeroPadding" ? __ws_zero_unpad_bytes(ptBytes) : ptBytes;
        return __ws_make_word_array(finalBytes, finalBytes.length);
      },
    },
  };
  __ws_crypto_js.default = __ws_crypto_js;
  __ws_cheerio.default = __ws_cheerio;

  class __ws_EventEmitter {
    constructor() {
      this._ev = Object.create(null);
    }
    on(type, fn) {
      if (typeof fn !== "function") return this;
      if (!this._ev[type]) this._ev[type] = [];
      this._ev[type].push(fn);
      return this;
    }
    addListener(type, fn) {
      return this.on(type, fn);
    }
    once(type, fn) {
      const wrap = (...args) => {
        this.off(type, wrap);
        fn.apply(this, args);
      };
      wrap._orig = fn;
      return this.on(type, wrap);
    }
    off(type, fn) {
      if (!this._ev[type]) return this;
      this._ev[type] = this._ev[type].filter((l) => l !== fn && l._orig !== fn);
      return this;
    }
    removeListener(type, fn) {
      return this.off(type, fn);
    }
    removeAllListeners(type) {
      if (type === undefined) this._ev = Object.create(null);
      else delete this._ev[type];
      return this;
    }
    emit(type, ...args) {
      const list = this._ev[type];
      if (!list || list.length === 0) return false;
      const copy = list.slice();
      for (let i = 0; i < copy.length; i++) copy[i].apply(this, args);
      return true;
    }
  }

  function __ws_assert(val, msg) {
    if (!val) throw new Error(msg || "Assertion failed");
  }
  __ws_assert.ok = __ws_assert;
  __ws_assert.strictEqual = function (a, b, msg) {
    if (a !== b) throw new Error(msg || "Expected " + a + " === " + b);
  };
  __ws_assert.deepStrictEqual = function (a, b, msg) {
    if (JSON.stringify(a) !== JSON.stringify(b)) {
      throw new Error(msg || "Values are not deeply equal");
    }
  };
  __ws_assert.default = __ws_assert;

  const __ws_node_crypto = {
    randomBytes: function (n) {
      const len = Math.max(0, Number(n) || 0);
      const b = Buffer.alloc(len);
      for (let i = 0; i < len; i++) b[i] = Math.floor(Math.random() * 256);
      return b;
    },
    createHash: function (algo) {
      const a = String(algo || "").toLowerCase();
      const chunks = [];
      return {
        update: function (data, enc) {
          chunks.push(data instanceof Uint8Array ? data : Buffer.from(String(data || ""), enc));
          return this;
        },
        digest: function (enc) {
          const all = Buffer.concat(chunks);
          const hex =
            a === "md5"
              ? __ext_md5_hex(__ws_bytes_to_hex(all))
              : __ext_sha256_hex(__ws_bytes_to_hex(all));
          return enc ? Buffer.from(hex, "hex").toString(enc) : Buffer.from(hex, "hex");
        },
      };
    },
    createHmac: function (algo, key) {
      const keyBytes = key instanceof Uint8Array ? key : Buffer.from(String(key || ""), "utf8");
      const chunks = [];
      return {
        update: function (data, enc) {
          chunks.push(data instanceof Uint8Array ? data : Buffer.from(String(data || ""), enc));
          return this;
        },
        digest: function (enc) {
          const all = Buffer.concat(chunks);
          const hex = __ext_hmac_sha256_hex(__ws_bytes_to_hex(keyBytes), __ws_bytes_to_hex(all));
          return enc ? Buffer.from(hex, "hex").toString(enc) : Buffer.from(hex, "hex");
        },
      };
    },
  };

  const __ws_path = {
    join: function () {
      return Array.prototype.slice
        .call(arguments)
        .filter(Boolean)
        .join("/")
        .replace(/\/+/g, "/");
    },
    basename: function (p) {
      const parts = String(p || "").split(/[\\/]/).filter(Boolean);
      return parts.length ? parts[parts.length - 1] : "";
    },
    dirname: function (p) {
      const s = String(p || "");
      const idx = Math.max(s.lastIndexOf("/"), s.lastIndexOf("\\"));
      return idx <= 0 ? (idx === 0 ? "/" : ".") : s.slice(0, idx);
    },
    extname: function (p) {
      const base = __ws_path.basename(p);
      const idx = base.lastIndexOf(".");
      return idx > 0 ? base.slice(idx) : "";
    },
    resolve: function () {
      return __ws_path.join.apply(null, arguments);
    },
  };

  // --- CommonJS require() ---
  globalThis.require = function (name) {
    const mod = String(name || "").trim().replace(/^node:/, "");
    if (mod === "cheerio" || mod === "cheerio-without-node-native") {
      return __ws_cheerio;
    }
    if (mod === "axios") {
      return __ws_axios_request;
    }
    if (mod === "crypto-js") {
      return __ws_crypto_js;
    }
    if (mod === "buffer") {
      return { Buffer: Buffer };
    }
    if (mod === "util") {
      return { types: {} };
    }
    if (mod === "util/types") {
      return {
        isUint8Array: (v) => v instanceof Uint8Array,
        isAnyArrayBuffer: (v) => v instanceof ArrayBuffer,
        isPromise: (v) => Boolean(v && typeof v.then === "function"),
        isRegExp: (v) => v instanceof RegExp,
      };
    }
    if (mod === "events") {
      __ws_EventEmitter.EventEmitter = __ws_EventEmitter;
      return __ws_EventEmitter;
    }
    if (mod === "assert") {
      return __ws_assert;
    }
    if (mod === "timers") {
      return {
        setTimeout: globalThis.setTimeout,
        clearTimeout: globalThis.clearTimeout,
        setInterval: globalThis.setInterval,
        clearInterval: globalThis.clearInterval,
      };
    }
    if (mod === "path") {
      return __ws_path;
    }
    if (mod === "crypto") {
      return __ws_node_crypto;
    }
    if (mod === "url") {
      return {
        URL: URL,
        URLSearchParams: URLSearchParams,
        parse: function (u) {
          return new URL(u);
        },
        resolve: function (from, to) {
          return new URL(to, from).toString();
        },
      };
    }
    if (mod === "querystring") {
      return {
        parse: function (s) {
          const out = {};
          const sp = new URLSearchParams(s);
          for (let i = 0; i < sp._pairs.length; i++) {
            out[sp._pairs[i][0]] = sp._pairs[i][1];
          }
          return out;
        },
        stringify: function (obj) {
          return new URLSearchParams(obj).toString();
        },
      };
    }
    if (
      mod === "stream" ||
      mod === "zlib" ||
      mod === "net" ||
      mod === "tls" ||
      mod === "http" ||
      mod === "https" ||
      mod === "http2" ||
      mod === "diagnostics_channel" ||
      mod === "async_hooks" ||
      mod === "ws"
    ) {
      return {};
    }
    throw new Error(
      "Module '" + mod + "' is not available in WinStream's JS sandbox"
    );
  };
})();
