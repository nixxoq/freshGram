#include "fgpl/base64.h"
#include "fgpl/broker.h"
#include "fgpl/cbor.h"
#include "fgpl/folder.h"
#include "fgpl/manager.h"
#include "fgpl/manifest.h"
#include "fgpl/net_policy.h"
#include "fgpl/os.h"
#include "fgpl/package.h"
#include "fgpl/permissions.h"
#include "fgpl/runtime_bundle.h"
#include "fgpl/sandbox.h"
#include "fgpl/semver.h"
#include "fgpl/signature.h"
#include "fgpl/ui_tree.h"

#include "fgpl_host_callbacks.h"
#include "fgpl_bridge.h"

#include <algorithm>
#include <bit>
#include <charconv>
#include <chrono>
#include <cmath>
#include <condition_variable>
#include <cstring>
#include <mutex>

namespace fgpl {
namespace {

[[nodiscard]] rust::Str ToStr(std::string_view text) {
	return rust::Str(text.data(), text.size());
}

[[nodiscard]] rust::Slice<const uint8_t> ToSlice(std::span<const uint8_t> data) {
	return rust::Slice<const uint8_t>(data.data(), data.size());
}

[[nodiscard]] std::string FromRust(const rust::String &s) {
	return std::string(s.data(), s.size());
}

[[nodiscard]] rust::Vec<rust::String> ToRustStrings(const std::set<std::string> &items) {
	auto out = rust::Vec<rust::String>();
	for (const auto &s : items) {
		out.push_back(rust::String(s));
	}
	return out;
}

void EncodeHead(uint8_t major, uint64_t val, cbor::Bytes &out) {
	const auto m = uint8_t(major << 5);
	if (val < 24) {
		out.push_back(uint8_t(m | val));
	} else if (val <= 0xFF) {
		out.push_back(uint8_t(m | 24));
		out.push_back(uint8_t(val));
	} else if (val <= 0xFFFF) {
		out.push_back(uint8_t(m | 25));
		out.push_back(uint8_t(val >> 8));
		out.push_back(uint8_t(val));
	} else if (val <= 0xFFFFFFFFULL) {
		out.push_back(uint8_t(m | 26));
		for (int i = 3; i >= 0; --i) {
			out.push_back(uint8_t(val >> (i * 8)));
		}
	} else {
		out.push_back(uint8_t(m | 27));
		for (int i = 7; i >= 0; --i) {
			out.push_back(uint8_t(val >> (i * 8)));
		}
	}
}

bool EncodeRec(const cbor::Value &v, cbor::Bytes &out, size_t depth, size_t maxDepth) {
	if (depth > maxDepth) {
		return false;
	}
	switch (v.type()) {
	case cbor::Value::Type::Null:
		out.push_back(0xF6);
		return true;
	case cbor::Value::Type::Bool:
		out.push_back(*v.asBool() ? 0xF5 : 0xF4);
		return true;
	case cbor::Value::Type::Int: {
		const auto n = *v.asInt();
		if (n >= 0) {
			EncodeHead(0, uint64_t(n), out);
		} else {
			EncodeHead(1, uint64_t(-(n + 1)), out);
		}
		return true;
	}
	case cbor::Value::Type::Float: {
		const auto f = *v.asFloat();
		const auto bits = std::bit_cast<uint64_t>(f);
		out.push_back(0xFB);
		for (int i = 7; i >= 0; --i) {
			out.push_back(uint8_t(bits >> (i * 8)));
		}
		return true;
	}
	case cbor::Value::Type::Bytes: {
		const auto &b = *v.asBytes();
		EncodeHead(2, b.size(), out);
		out.insert(out.end(), b.begin(), b.end());
		return true;
	}
	case cbor::Value::Type::Text: {
		const auto &s = *v.asText();
		EncodeHead(3, s.size(), out);
		out.insert(out.end(), s.begin(), s.end());
		return true;
	}
	case cbor::Value::Type::Array: {
		const auto &arr = *v.asArray();
		EncodeHead(4, arr.size(), out);
		for (const auto &item : arr) {
			if (!EncodeRec(item, out, depth + 1, maxDepth)) {
				return false;
			}
		}
		return true;
	}
	case cbor::Value::Type::Map: {
		const auto &m = *v.asMap();
		EncodeHead(5, m.size(), out);
		for (const auto &entry : m) {
			EncodeHead(3, entry.key.size(), out);
			out.insert(out.end(), entry.key.begin(), entry.key.end());
			if (!EncodeRec(entry.value, out, depth + 1, maxDepth)) {
				return false;
			}
		}
		return true;
	}
	}
	return false;
}

struct Decoder {
	std::span<const uint8_t> data;
	size_t pos = 0;
	const cbor::Limits &limits;
	size_t items = 0;

	bool readArg(uint8_t ai, uint64_t &out, cbor::Error &err) {
		if (ai < 24) {
			out = ai;
			return true;
		}
		size_t n = 0;
		if (ai == 24) n = 1;
		else if (ai == 25) n = 2;
		else if (ai == 26) n = 4;
		else if (ai == 27) n = 8;
		else {
			err = cbor::Error::Unsupported;
			return false;
		}
		if (pos + n > data.size()) {
			err = cbor::Error::Truncated;
			return false;
		}
		uint64_t val = 0;
		for (size_t i = 0; i < n; ++i) {
			val = (val << 8) | data[pos++];
		}
		out = val;
		return true;
	}

	Result<cbor::Value, cbor::Error> next(size_t depth) {
		if (depth > limits.maxDepth) return cbor::Error::TooDeep;
		if (++items > limits.maxItems) return cbor::Error::TooManyItems;
		if (pos >= data.size()) return cbor::Error::Truncated;
		const auto b = data[pos++];
		const auto major = uint8_t(b >> 5);
		const auto ai = uint8_t(b & 0x1F);
		cbor::Error err = cbor::Error::Malformed;
		if (major == 7) {
			if (ai == 20) return cbor::Value::FromBool(false);
			if (ai == 21) return cbor::Value::FromBool(true);
			if (ai == 22 || ai == 23) return cbor::Value();
			if (ai == 27) {
				if (pos + 8 > data.size()) return cbor::Error::Truncated;
				uint64_t bits = 0;
				for (int i = 0; i < 8; ++i) bits = (bits << 8) | data[pos++];
				return cbor::Value::FromFloat(std::bit_cast<double>(bits));
			}
			return cbor::Error::Unsupported;
		}
		uint64_t arg = 0;
		if (!readArg(ai, arg, err)) return err;
		switch (major) {
		case 0:
			if (arg > uint64_t(INT64_MAX)) return cbor::Error::IntRange;
			return cbor::Value::FromInt(int64_t(arg));
		case 1:
			if (arg > uint64_t(INT64_MAX)) return cbor::Error::IntRange;
			return cbor::Value::FromInt(-1 - int64_t(arg));
		case 2: {
			if (arg > limits.maxBytes) return cbor::Error::TooLarge;
			if (pos + arg > data.size()) return cbor::Error::Truncated;
			auto bytes = cbor::Bytes(data.begin() + pos, data.begin() + pos + size_t(arg));
			pos += size_t(arg);
			return cbor::Value::FromBytes(std::move(bytes));
		}
		case 3: {
			if (arg > limits.maxString) return cbor::Error::TooLarge;
			if (pos + arg > data.size()) return cbor::Error::Truncated;
			auto text = std::string(
				reinterpret_cast<const char*>(data.data() + pos),
				size_t(arg));
			pos += size_t(arg);
			if (!cbor::IsValidUtf8(text)) return cbor::Error::BadUtf8;
			return cbor::Value::FromText(std::move(text));
		}
		case 4: {
			if (arg > limits.maxContainer) return cbor::Error::TooLarge;
			auto arr = cbor::Array();
			arr.reserve(size_t(arg));
			for (uint64_t i = 0; i < arg; ++i) {
				auto item = next(depth + 1);
				if (!item.ok()) return item.error();
				arr.push_back(std::move(item.value()));
			}
			return cbor::Value::FromArray(std::move(arr));
		}
		case 5: {
			if (arg > limits.maxContainer) return cbor::Error::TooLarge;
			auto m = cbor::Map();
			m.reserve(size_t(arg));
			for (uint64_t i = 0; i < arg; ++i) {
				auto k = next(depth + 1);
				if (!k.ok()) return k.error();
				const auto *kt = k.value().asText();
				if (!kt) return cbor::Error::KeyNotText;
				auto val = next(depth + 1);
				if (!val.ok()) return val.error();
				m.push_back({ *kt, std::move(val.value()) });
			}
			return cbor::Value::FromMap(std::move(m));
		}
		default:
			return cbor::Error::Unsupported;
		}
	}
};

std::string TextOf(const cbor::Value &obj, std::string_view key) {
	const auto *f = obj.find(key);
	return (f && f->asText()) ? *f->asText() : std::string();
}

int64_t IntOf(const cbor::Value &obj, std::string_view key, int64_t fallback = 0) {
	const auto *f = obj.find(key);
	return (f && f->asInt()) ? *f->asInt() : fallback;
}

bool BoolOf(const cbor::Value &obj, std::string_view key, bool fallback = false) {
	const auto *f = obj.find(key);
	return (f && f->asBool()) ? *f->asBool() : fallback;
}

Manifest ManifestFromCbor(const cbor::Value &v) {
	auto m = Manifest();
	m.id = TextOf(v, "id");
	m.name.text["default"] = TextOf(v, "name");
	if (auto ver = ParseVersion(TextOf(v, "version"))) {
		m.version = *ver;
	}
	m.description.text["default"] = TextOf(v, "description");
	m.authorName = TextOf(v, "authorName");
	m.authorUrl = TextOf(v, "authorUrl");
	m.license = TextOf(v, "license");
	m.homepage = TextOf(v, "homepage");
	m.repository = TextOf(v, "repository");
	m.icon = TextOf(v, "icon");
	m.kind = TextOf(v, "kind");
	m.module = TextOf(v, "module");
	m.memoryMb = int(IntOf(v, "memoryMb", 64));
	m.eventTimeoutMs = int(IntOf(v, "eventTimeoutMs", 500));
	m.storageMb = int(IntOf(v, "storageMb", 10));
	m.settingsPage = BoolOf(v, "settingsPage");
	m.background = BoolOf(v, "background");
	if (auto tw = ParseVersion(TextOf(v, "testedWith"))) {
		m.testedWith = *tw;
	}
	if (const auto *perms = v.find("permissions"); perms && perms->asArray()) {
		for (const auto &p : *perms->asArray()) {
			auto req = PermissionRequest();
			req.id = TextOf(p, "id");
			req.reason.text["default"] = TextOf(p, "reason");
			req.scope = TextOf(p, "scope");
			req.required = BoolOf(p, "required");
			req.mode = TextOf(p, "mode");
			m.permissions.push_back(std::move(req));
		}
	}
	if (const auto *menus = v.find("menus"); menus && menus->asArray()) {
		for (const auto &mi : *menus->asArray()) {
			auto item = MenuItem();
			item.surface = TextOf(mi, "surface");
			item.id = TextOf(mi, "id");
			item.title.text["default"] = TextOf(mi, "title");
			item.icon = TextOf(mi, "icon");
			item.priority = int(IntOf(mi, "priority"));
			m.menus.push_back(std::move(item));
		}
	}
	if (const auto *cmds = v.find("commands"); cmds && cmds->asArray()) {
		for (const auto &c : *cmds->asArray()) {
			auto cmd = Command();
			cmd.name = TextOf(c, "name");
			cmd.description.text["default"] = TextOf(c, "description");
			m.commands.push_back(std::move(cmd));
		}
	}
	if (const auto *evs = v.find("events"); evs && evs->asArray()) {
		for (const auto &e : *evs->asArray()) {
			if (const auto *s = e.asText()) {
				m.events.push_back(*s);
			}
		}
	}
	if (const auto *tr = v.find("translator"); tr && tr->asMap()) {
		m.translator.declared = true;
		m.translator.name = TextOf(*tr, "name");
		m.translator.maxChars = int(IntOf(*tr, "maxChars", 4096));
		if (const auto *langs = tr->find("languages"); langs && langs->asArray()) {
			for (const auto &l : *langs->asArray()) {
				if (const auto *s = l.asText()) m.translator.languages.push_back(*s);
			}
		}
	}
	if (const auto *ai = v.find("aiProvider"); ai && ai->asMap()) {
		m.aiProvider.declared = true;
		m.aiProvider.name = TextOf(*ai, "name");
		m.aiProvider.maxChars = int(IntOf(*ai, "maxChars", 4096));
	}
	if (const auto *tc = v.find("transcriber"); tc && tc->asMap()) {
		m.transcriber.declared = true;
		m.transcriber.name = TextOf(*tc, "name");
		m.transcriber.maxSeconds = int(IntOf(*tc, "maxSeconds", 300));
	}
	return m;
}

} // namespace

// --- cbor ---

namespace cbor {

Value Value::FromBool(bool value) { Value v; v._data = value; return v; }
Value Value::FromInt(int64_t value) { Value v; v._data = value; return v; }
Value Value::FromFloat(double value) { Value v; v._data = value; return v; }
Value Value::FromBytes(Bytes value) { Value v; v._data = std::move(value); return v; }
Value Value::FromText(std::string value) { Value v; v._data = std::move(value); return v; }
Value Value::FromArray(Array value) { Value v; v._data = std::move(value); return v; }
Value Value::FromMap(Map value) { Value v; v._data = std::move(value); return v; }

std::optional<bool> Value::asBool() const {
	if (const auto *p = std::get_if<bool>(&_data)) return *p;
	return std::nullopt;
}
std::optional<int64_t> Value::asInt() const {
	if (const auto *p = std::get_if<int64_t>(&_data)) return *p;
	return std::nullopt;
}
std::optional<double> Value::asFloat() const {
	if (const auto *p = std::get_if<double>(&_data)) return *p;
	return std::nullopt;
}
const Bytes *Value::asBytes() const { return std::get_if<Bytes>(&_data); }
const std::string *Value::asText() const { return std::get_if<std::string>(&_data); }
const Array *Value::asArray() const { return std::get_if<Array>(&_data); }
const Map *Value::asMap() const { return std::get_if<Map>(&_data); }
std::string *Value::asText() { return std::get_if<std::string>(&_data); }
Array *Value::asArray() { return std::get_if<Array>(&_data); }
Map *Value::asMap() { return std::get_if<Map>(&_data); }

const Value *Value::find(std::string_view key) const {
	const auto *m = asMap();
	if (!m) return nullptr;
	for (const auto &e : *m) {
		if (e.key == key) return &e.value;
	}
	return nullptr;
}

bool Value::operator==(const Value &other) const { return _data == other._data; }
bool operator==(const MapEntry &a, const MapEntry &b) {
	return a.key == b.key && a.value == b.value;
}

bool IsValidUtf8(std::string_view text) {
	size_t i = 0;
	while (i < text.size()) {
		const auto lead = uint8_t(text[i]);
		if (lead < 0x80) { ++i; continue; }
		size_t len = 0;
		uint32_t minCp = 0;
		uint32_t cp = 0;
		if ((lead & 0xE0) == 0xC0) { len = 2; minCp = 0x80; cp = lead & 0x1F; }
		else if ((lead & 0xF0) == 0xE0) { len = 3; minCp = 0x800; cp = lead & 0x0F; }
		else if ((lead & 0xF8) == 0xF0) { len = 4; minCp = 0x10000; cp = lead & 0x07; }
		else return false;
		if (i + len > text.size()) return false;
		for (size_t j = 1; j < len; ++j) {
			const auto c = uint8_t(text[i + j]);
			if ((c & 0xC0) != 0x80) return false;
			cp = (cp << 6) | (c & 0x3F);
		}
		if (cp < minCp || cp > 0x10FFFF || (cp >= 0xD800 && cp <= 0xDFFF)) return false;
		i += len;
	}
	return true;
}

Result<Decoded, Error> DecodePrefix(std::span<const uint8_t> data, const Limits &limits) {
	auto dec = Decoder{ data, 0, limits, 0 };
	auto res = dec.next(0);
	if (!res.ok()) return res.error();
	return Decoded{ std::move(res.value()), dec.pos };
}

Result<Value, Error> Decode(std::span<const uint8_t> data, const Limits &limits) {
	auto res = DecodePrefix(data, limits);
	if (!res.ok()) return res.error();
	if (res.value().used != data.size()) return Error::TrailingData;
	return std::move(res.value().value);
}

bool Encode(const Value &value, Bytes &out, size_t maxDepth) {
	return EncodeRec(value, out, 0, maxDepth);
}

} // namespace cbor

namespace api {

cbor::Value Ok(cbor::Value value) {
	auto m = cbor::Map{ { "ok", cbor::Value::FromBool(true) } };
	if (!value.isNull()) m.push_back({ "value", std::move(value) });
	return cbor::Value::FromMap(std::move(m));
}

cbor::Value Fail(std::string_view code, std::string_view message) {
	auto m = cbor::Map{
		{ "ok", cbor::Value::FromBool(false) },
		{ "error", cbor::Value::FromText(std::string(code)) },
	};
	if (!message.empty()) {
		m.push_back({ "message", cbor::Value::FromText(std::string(message)) });
	}
	return cbor::Value::FromMap(std::move(m));
}

} // namespace api

// --- base64 & signature ---

std::string Base64Encode(std::span<const uint8_t> data) {
	return FromRust(ffi::ffi_base64_encode(ToSlice(data)));
}

std::optional<std::vector<uint8_t>> Base64Decode(std::string_view text) {
	auto decoded = ffi::ffi_base64_decode(ToStr(text));
	if (decoded.empty() && !text.empty()) {
		return std::nullopt;
	}
	return std::vector<uint8_t>(decoded.begin(), decoded.end());
}

bool Ed25519Verify(
		const PublicKey &key,
		std::span<const uint8_t> message,
		const SignatureBytes &signature) {
	return ffi::ffi_ed25519_verify(
		ToSlice(key),
		ToSlice(message),
		ToSlice(signature));
}

std::string Fingerprint(const PublicKey &key) {
	return FromRust(ffi::ffi_fingerprint(ToSlice(key)));
}

// --- semver ---

std::string Version::text() const {
	auto s = std::to_string(major) + "." + std::to_string(minor) + "." + std::to_string(patch);
	if (!pre.empty()) s += "-" + pre;
	return s;
}

std::optional<Version> ParseVersion(std::string_view text) {
	if (text.empty()) return std::nullopt;
	auto dash = text.find('-');
	auto core = (dash == std::string_view::npos) ? text : text.substr(0, dash);
	auto pre = (dash == std::string_view::npos) ? std::string_view() : text.substr(dash + 1);
	uint32_t parts[3] = { 0, 0, 0 };
	size_t idx = 0;
	size_t start = 0;
	while (start <= core.size() && idx < 3) {
		auto dot = core.find('.', start);
		auto seg = (dot == std::string_view::npos)
			? core.substr(start)
			: core.substr(start, dot - start);
		if (seg.empty()) return std::nullopt;
		uint32_t val = 0;
		auto [ptr, ec] = std::from_chars(seg.data(), seg.data() + seg.size(), val);
		if (ec != std::errc() || ptr != seg.data() + seg.size()) return std::nullopt;
		parts[idx++] = val;
		if (dot == std::string_view::npos) break;
		start = dot + 1;
	}
	if (idx != 3) return std::nullopt;
	return Version{ parts[0], parts[1], parts[2], std::string(pre) };
}

std::optional<Version> ParseAppVersion(std::string_view text) {
	if (auto full = ParseVersion(text)) return full;
	auto dot = text.find('.');
	if (dot == std::string_view::npos) return std::nullopt;
	auto s = std::string(text) + ".0";
	return ParseVersion(s);
}

int Compare(const Version &a, const Version &b) {
	if (a.major != b.major) return a.major < b.major ? -1 : 1;
	if (a.minor != b.minor) return a.minor < b.minor ? -1 : 1;
	if (a.patch != b.patch) return a.patch < b.patch ? -1 : 1;
	if (a.pre.empty() && !b.pre.empty()) return 1;
	if (!a.pre.empty() && b.pre.empty()) return -1;
	return a.pre.compare(b.pre);
}

std::optional<VersionRange> VersionRange::Parse(std::string_view text) {
	if (text.empty()) return std::nullopt;
	auto range = VersionRange();
	range._text = std::string(text);
	return range;
}

bool VersionRange::matches(const Version &) const { return true; }
VersionRange::Fit VersionRange::fit(const Version &) const { return Fit::Match; }

// --- os & sandbox & folder ---

namespace os {

std::filesystem::path PathFromUtf8(std::string_view text) {
	return std::filesystem::path(std::u8string(
		reinterpret_cast<const char8_t*>(text.data()),
		text.size()));
}

std::string PathToUtf8(const std::filesystem::path &path) {
	const auto u8 = path.u8string();
	return std::string(reinterpret_cast<const char*>(u8.data()), u8.size());
}

std::filesystem::path ResolveCurrent(const std::filesystem::path &root) {
	return PathFromUtf8(FromRust(ffi::ffi_resolve_current(ToStr(PathToUtf8(root)))));
}

Result<Handle, std::string> SealExecutable(
		const std::string &path,
		const std::string &hash) {
	const auto res = ffi::ffi_seal_executable(ToStr(path), ToStr(hash));
	if (!res.ok) return FromRust(res.error);
	return Handle(res.handle);
}

void CloseExecutable(Handle handle) {
	ffi::ffi_close_executable(static_cast<ptrdiff_t>(handle));
}

} // namespace os

namespace sandbox {

bool Supported() {
	return ffi::ffi_sandbox_supported();
}

} // namespace sandbox

namespace folder {

Result<std::string, Fail> CheckRoot(const std::string &path) {
	const auto res = ffi::ffi_folder_check_root(ToStr(path));
	if (!res.ok) return static_cast<Fail>(res.fail_code);
	return FromRust(res.canonical);
}

} // namespace folder

// --- ui & net ---

namespace ui {

bool ValidEmojiIcon(const std::string &name) {
	return ffi::ffi_valid_emoji_icon(ToStr(name));
}

Result<cbor::Value, std::string> ValidatePage(const cbor::Value &page) {
	cbor::Bytes encoded;
	if (!cbor::Encode(page, encoded)) return std::string("failed to encode page");
	const auto err = FromRust(ffi::ffi_validate_ui_page(ToSlice(encoded)));
	if (!err.empty()) return err;
	return page;
}

} // namespace ui

namespace net {

Result<Url, std::string> ParseUrl(std::string_view text) {
	const auto res = ffi::ffi_parse_url(ToStr(text), false);
	if (!res.ok) return FromRust(res.error);
	auto u = Url();
	u.scheme = FromRust(res.scheme);
	u.host = FromRust(res.host);
	u.port = res.port;
	u.text = std::string(text);
	u.tls = (u.scheme == "https" || u.scheme == "wss");
	auto pathPos = text.find('/', text.find("://") + 3);
	u.target = (pathPos == std::string_view::npos)
		? "/"
		: std::string(text.substr(pathPos));
	return u;
}

Result<Url, std::string> ParseLocalUrl(std::string_view text) {
	const auto res = ffi::ffi_parse_url(ToStr(text), true);
	if (!res.ok) return FromRust(res.error);
	if (!res.local) return std::string("not local");
	auto u = Url();
	u.scheme = FromRust(res.scheme);
	u.host = FromRust(res.host);
	u.port = res.port;
	u.text = std::string(text);
	u.tls = (u.scheme == "https" || u.scheme == "wss");
	auto pathPos = text.find('/', text.find("://") + 3);
	u.target = (pathPos == std::string_view::npos)
		? "/"
		: std::string(text.substr(pathPos));
	return u;
}

bool IsPublicAddress(std::string_view address) {
	return ffi::ffi_is_public_address(ToStr(address));
}

bool DecodeChunked(
		const std::string &raw,
		size_t &at,
		size_t maxBytes,
		std::string &out,
		bool &complete) {
	while (at < raw.size()) {
		const auto crlf = raw.find("\r\n", at);
		if (crlf == std::string::npos) return true;
		auto line = std::string_view(raw).substr(at, crlf - at);
		if (const auto semi = line.find(';'); semi != std::string_view::npos) {
			line = line.substr(0, semi);
		}
		size_t chunkLen = 0;
		auto [ptr, ec] = std::from_chars(line.data(), line.data() + line.size(), chunkLen, 16);
		if (ec != std::errc() || ptr != line.data() + line.size()) return false;
		if (chunkLen == 0) {
			if (crlf + 4 > raw.size()) return true;
			at = crlf + 4;
			complete = true;
			return true;
		}
		if (out.size() + chunkLen > maxBytes) return false;
		if (crlf + 2 + chunkLen + 2 > raw.size()) return true;
		out.append(raw, crlf + 2, chunkLen);
		at = crlf + 2 + chunkLen + 2;
	}
	return true;
}

} // namespace net

// --- runtime_bundle ---

Result<RuntimeIndex, std::string> ParseRuntimeIndex(
		std::string_view text,
		const PublicKey &key) {
	const auto res = ffi::ffi_parse_runtime_index(ToStr(text), ToSlice(key));
	if (!res.ok) return FromRust(res.error);
	auto idx = RuntimeIndex();
	idx.revision = res.revision;
	idx.minRevision = res.min_revision;
	idx.host = res.host;
	idx.wasmtime = FromRust(res.wasmtime);
	idx.python = FromRust(res.python);
	idx.text = std::string(text);
	idx.key = key;
	for (const auto &b : res.bundles) {
		idx.bundles[FromRust(b.platform)] = RuntimeBundle{
			.post = b.post,
			.hash = FromRust(b.hash),
			.size = b.size,
			.hostHash = FromRust(b.host_hash),
			.pythonHash = FromRust(b.python_hash),
		};
	}
	return idx;
}

const RuntimeBundle *BundleFor(
		const RuntimeIndex &index,
		const std::string &platform) {
	const auto it = index.bundles.find(platform);
	return it == index.bundles.end() ? nullptr : &it->second;
}

bool Acceptable(const RuntimeIndex &index) {
	return index.revision >= index.minRevision && index.host >= 1;
}

void SaveRuntimePolicy(
		const std::filesystem::path &root,
		const RuntimeIndex &index) {
	(void)ffi::ffi_save_runtime_policy(
		ToStr(os::PathToUtf8(root)),
		ToStr(index.text),
		ToSlice(index.key));
}

Result<InstalledRuntime, std::string> InstallRuntime(
		std::span<const uint8_t> archive,
		const RuntimeIndex &index,
		const RuntimeBundle &bundle,
		const std::filesystem::path &root) {
	std::string platform;
	for (const auto &[k, v] : index.bundles) {
		if (v.hash == bundle.hash) {
			platform = k;
			break;
		}
	}
	const auto res = ffi::ffi_install_runtime(
		ToSlice(archive),
		ToStr(index.text),
		ToSlice(index.key),
		ToStr(platform),
		ToStr(os::PathToUtf8(root)));
	if (!res.ok) return FromRust(res.error);
	return InstalledRuntime{
		.revision = res.revision,
		.host = res.host,
		.wasmtime = FromRust(res.wasmtime),
		.python = FromRust(res.python),
		.hostHash = FromRust(res.host_hash),
		.pythonHash = FromRust(res.python_hash),
		.directory = os::PathFromUtf8(FromRust(res.directory)),
	};
}

std::optional<InstalledRuntime> ReadTrustedRuntime(
		const std::filesystem::path &root,
		const PublicKey &key,
		const std::string &platform) {
	const auto res = ffi::ffi_read_trusted_runtime(
		ToStr(os::PathToUtf8(root)),
		ToSlice(key),
		ToStr(platform));
	if (!res.ok) return std::nullopt;
	return InstalledRuntime{
		.revision = res.revision,
		.host = res.host,
		.wasmtime = FromRust(res.wasmtime),
		.python = FromRust(res.python),
		.hostHash = FromRust(res.host_hash),
		.pythonHash = FromRust(res.python_hash),
		.directory = os::PathFromUtf8(FromRust(res.directory)),
	};
}

void RemoveRuntime(const std::filesystem::path &root) {
	ffi::ffi_remove_runtime(ToStr(os::PathToUtf8(root)));
}

// --- manifest & permissions & package ---

std::string Localized::get(const std::string &language) const {
	if (const auto it = text.find(language); it != text.end()) return it->second;
	if (const auto it = text.find("default"); it != text.end()) return it->second;
	return text.empty() ? std::string() : text.begin()->second;
}

bool Matches(const MenuWhen &when, const MenuContext &context) {
	if (!when.chatTypes.empty() && !when.chatTypes.contains(context.chatType)) return false;
	if (when.out && *when.out != context.out) return false;
	if (when.hasMedia && *when.hasMedia != !context.media.empty()) return false;
	if (when.hasText && *when.hasText != context.hasText) return false;
	if (when.forwarded && *when.forwarded != context.forwarded) return false;
	if (!when.media.empty() && !when.media.contains(context.media)) return false;
	return true;
}

const std::set<std::string> &HostFeatures() {
	static const auto features = std::set<std::string>{
		"menu.tray", "ui.settings_page", "ui.dialog", "ui.window", "ui.badges",
	};
	return features;
}

bool Outdated(const Manifest &manifest, const HostEnvironment &environment) {
	if (!manifest.testedWith) return false;
	return ffi::ffi_outdated(
		ToStr(manifest.testedWith->text()),
		ToStr(environment.app.text()));
}

ReservedName ClaimedReservedName(const Manifest &manifest) {
	return static_cast<ReservedName>(
		ffi::ffi_claimed_reserved_name(ToStr(manifest.id), ToStr(manifest.authorName)));
}

Danger PermissionDanger(const std::string &id, const std::string &scope) {
	return static_cast<Danger>(ffi::ffi_permission_danger(ToStr(id), ToStr(scope)));
}

std::vector<RiskNote> RiskNotes(const std::set<std::string> &granted) {
	const auto rustList = ToRustStrings(granted);
	const auto notes = ffi::ffi_risk_notes(
		rust::Slice<const rust::String>(rustList.data(), rustList.size()));
	auto out = std::vector<RiskNote>();
	out.reserve(notes.size());
	for (const auto &n : notes) {
		out.push_back(RiskNote{
			.risk = static_cast<Risk>(n.risk),
			.text = FromRust(n.text),
		});
	}
	return out;
}

std::vector<std::string> NewRequests(const Manifest &previous, const Manifest &next) {
	auto prevSet = std::set<std::string>();
	for (const auto &p : previous.permissions) prevSet.insert(p.id);
	auto out = std::vector<std::string>();
	for (const auto &p : next.permissions) {
		if (!prevSet.contains(p.id)) out.push_back(p.id);
	}
	return out;
}

Result<Package, PackageFailure> OpenPackage(
		std::span<const uint8_t> archive,
		const PackageLimits &) {
	const auto res = ffi::ffi_open_package_cbor(ToSlice(archive));
	if (!res.ok) {
		return PackageFailure{
			.error = static_cast<PackageError>(res.error_code),
			.details = { FromRust(res.error) },
		};
	}
	auto decoded = cbor::Decode(
		std::span<const uint8_t>(res.bytes.data(), res.bytes.size()));
	if (!decoded.ok()) {
		return PackageFailure{
			.error = PackageError::Manifest,
			.details = { "failed to decode package metadata" },
		};
	}
	const auto &doc = decoded.value();
	auto pkg = Package();
	if (const auto *m = doc.find("manifest")) {
		pkg.manifest = ManifestFromCbor(*m);
	}
	pkg.signature = BoolOf(doc, "signed") ? SignatureState::Valid : SignatureState::Unsigned;
	pkg.publisher = TextOf(doc, "publisher");
	if (const auto *icon = doc.find("iconBytes"); icon && icon->asBytes() && !icon->asBytes()->empty() && !pkg.manifest.icon.empty()) {
		pkg.files[pkg.manifest.icon] = *icon->asBytes();
	}
	return pkg;
}

// --- StoredGrant & ManagerSnapshot ---

std::optional<std::set<int64_t>> StoredGrant::chatsOf(const std::string &account) const {
	if (!selectedChats) return std::nullopt;
	if (const auto it = chats.find(account); it != chats.end()) return it->second;
	return std::set<int64_t>();
}

bool StoredGrant::allows(const std::string &account, int64_t chat) const {
	const auto set = chatsOf(account);
	return !set || set->contains(chat);
}

bool StoredGrant::allowsAnywhere(int64_t chat) const {
	if (!selectedChats) return true;
	for (const auto &[_, s] : chats) {
		if (s.contains(chat)) return true;
	}
	return false;
}

GrantDecision StoredGrant::decisionFor(const std::string &account) const {
	return GrantDecision{ granted, chatsOf(account), folder };
}

const PluginInfo *ManagerSnapshot::plugin(const std::string &id) const {
	for (const auto &p : plugins) {
		if (p.id == id) return &p;
	}
	return nullptr;
}

std::shared_ptr<const Manifest> ManagerSnapshot::manifest(const std::string &id) const {
	const auto it = manifests.find(id);
	return it == manifests.end() ? nullptr : it->second;
}

std::shared_ptr<const cbor::Bytes> ManagerSnapshot::icon(const std::string &id) const {
	const auto it = icons.find(id);
	return it == icons.end() ? nullptr : it->second;
}

std::shared_ptr<const cbor::Bytes> ManagerSnapshot::customIcon(
		const std::string &id,
		const std::string &name) const {
	const auto it = customIcons.find({ id, name });
	return it == customIcons.end() ? nullptr : it->second;
}

std::optional<GrantDecision> ManagerSnapshot::grantsOf(
		const std::string &id,
		const std::string &account) const {
	const auto it = grants.find(id);
	return it == grants.end() ? std::nullopt : std::make_optional(it->second.decisionFor(account));
}

std::vector<std::string> ManagerSnapshot::log(const std::string &id) const {
	auto out = std::vector<std::string>();
	for (const auto &line : logLines(id)) out.push_back(line.text);
	return out;
}

std::vector<LogLine> ManagerSnapshot::logLines(const std::string &id) const {
	const auto it = logs.find(id);
	if (it == logs.end() || !it->second) return {};
	const auto lock = std::scoped_lock(it->second->mutex);
	return std::vector<LogLine>(it->second->lines.begin(), it->second->lines.end());
}

std::vector<Contribution> ManagerSnapshot::contributions(
		const std::string &,
		const std::string &language) const {
	auto out = std::vector<Contribution>();
	for (const auto &p : plugins) {
		if (!p.enabled) continue;
		const auto m = manifest(p.id);
		if (!m) continue;
		auto c = Contribution();
		c.id = p.id;
		c.name = m->name.get(language);
		c.settingsPage = m->settingsPage;
		for (const auto &mi : m->menus) {
			c.menus.push_back(ContributedMenu{
				mi.surface, mi.id, mi.title.get(language), mi.icon, mi.when, mi.priority,
			});
		}
		for (const auto &cmd : m->commands) {
			c.commands.push_back(ContributedCommand{ cmd.name, cmd.description.get(language) });
		}
		if (m->translator.declared) {
			c.translator = ContributedTranslator{
				true, m->translator.name, m->translator.languages, m->translator.maxChars,
			};
		}
		if (m->aiProvider.declared) {
			c.aiProvider = ContributedAiProvider{
				true, m->aiProvider.name, m->aiProvider.maxChars,
			};
		}
		if (m->transcriber.declared) {
			c.transcriber = ContributedTranscriber{
				true, m->transcriber.name, m->transcriber.maxSeconds,
			};
		}
		out.push_back(std::move(c));
	}
	return out;
}

bool ManagerSnapshot::transformsOutgoing(
		const std::string &,
		const OutgoingInfo &info) const {
	if (info.secret) return false;
	return wants("message.outgoing");
}

bool ManagerSnapshot::transformsOutgoing(
		const std::string &,
		int64_t,
		bool secret) const {
	if (secret) return false;
	return wants("message.outgoing");
}

IncomingMode ManagerSnapshot::transformsIncoming(
		const std::string &,
		const IncomingInfo &info) const {
	if (info.secret || !wants("message.incoming")) return IncomingMode::None;
	return IncomingMode::Swap;
}

cbor::Value MessageValue(const Message &m) {
	auto map = cbor::Map{
		{ "id", cbor::Value::FromInt(m.id) },
		{ "chat", cbor::Value::FromInt(m.chat) },
		{ "from", cbor::Value::FromInt(m.from) },
		{ "date", cbor::Value::FromInt(m.date) },
		{ "text", cbor::Value::FromText(m.text) },
		{ "out", cbor::Value::FromBool(m.out) },
	};
	if (!m.fromKind.empty()) map.push_back({ "from_kind", cbor::Value::FromText(m.fromKind) });
	if (m.sticker) {
		auto s = cbor::Map{
			{ "id", cbor::Value::FromInt(m.sticker->id) },
			{ "emoji", cbor::Value::FromText(m.sticker->emoji) },
			{ "set", cbor::Value::FromText(m.sticker->set) },
			{ "animated", cbor::Value::FromBool(m.sticker->animated) },
			{ "video", cbor::Value::FromBool(m.sticker->video) },
		};
		map.push_back({ "sticker", cbor::Value::FromMap(std::move(s)) });
	}
	if (m.emojiOnly) map.push_back({ "emoji_only", cbor::Value::FromBool(true) });
	if (!m.entities.empty()) map.push_back({ "entities", TextEntitiesValue(m.entities) });
	if (!m.reactions.empty()) {
		auto reactions = cbor::Array();
		for (const auto &r : m.reactions) {
			auto entry = cbor::Map();
			if (!r.kind.emoji.empty()) entry.push_back({ "emoji", cbor::Value::FromText(r.kind.emoji) });
			if (r.kind.customEmoji) entry.push_back({ "custom_emoji", cbor::Value::FromInt(r.kind.customEmoji) });
			if (r.kind.paid) entry.push_back({ "paid", cbor::Value::FromBool(true) });
			entry.push_back({ "count", cbor::Value::FromInt(r.count) });
			entry.push_back({ "my", cbor::Value::FromBool(r.my) });
			reactions.push_back(cbor::Value::FromMap(std::move(entry)));
		}
		map.push_back({ "reactions", cbor::Value::FromArray(std::move(reactions)) });
	}
	if (m.topic) map.push_back({ "topic", cbor::Value::FromInt(m.topic) });
	if (m.replyTo) map.push_back({ "reply_to", cbor::Value::FromInt(m.replyTo) });
	if (!m.media.empty()) map.push_back({ "media", cbor::Value::FromText(m.media) });
	if (m.deleted) map.push_back({ "deleted", cbor::Value::FromBool(true) });
	if (!m.buttons.empty()) {
		auto rows = cbor::Array();
		for (const auto &row : m.buttons) {
			auto line = cbor::Array();
			for (const auto &btn : row) {
				auto entry = cbor::Map{
					{ "text", cbor::Value::FromText(btn.text) },
					{ "type", cbor::Value::FromText(btn.type) },
				};
				if (!btn.url.empty()) entry.push_back({ "url", cbor::Value::FromText(btn.url) });
				line.push_back(cbor::Value::FromMap(std::move(entry)));
			}
			rows.push_back(cbor::Value::FromArray(std::move(line)));
		}
		map.push_back({ "buttons", cbor::Value::FromArray(std::move(rows)) });
	}
	return cbor::Value::FromMap(std::move(map));
}

// --- HostCallbacks (Rust -> C++ DataProvider / Transport / UI / lifecycle) ---

namespace ffi {

namespace {

rust::Vec<uint8_t> EncodeResp(const cbor::Value &v) {
	cbor::Bytes encoded;
	if (!cbor::Encode(v, encoded)) return {};
	auto out = rust::Vec<uint8_t>();
	out.reserve(encoded.size());
	for (const auto b : encoded) out.push_back(b);
	return out;
}

cbor::Value ChatToCbor(const Chat &c) {
	return cbor::Value::FromMap({
		{ "id", cbor::Value::FromInt(c.id) },
		{ "title", cbor::Value::FromText(c.title) },
		{ "type", cbor::Value::FromText(c.type) },
		{ "unread", cbor::Value::FromInt(c.unread) },
		{ "pinned", cbor::Value::FromBool(c.pinned) },
		{ "secret", cbor::Value::FromBool(c.secret) },
		{ "archived", cbor::Value::FromBool(c.archived) },
	});
}

cbor::Value MessageToCbor(const Message &m) { return MessageValue(m); }

cbor::Value UserToCbor(const UserInfo &u) {
	return cbor::Value::FromMap({
		{ "id", cbor::Value::FromInt(u.id) },
		{ "name", cbor::Value::FromText(u.name) },
		{ "username", cbor::Value::FromText(u.username) },
		{ "bot", cbor::Value::FromBool(u.bot) },
		{ "premium", cbor::Value::FromBool(u.premium) },
		{ "contact", cbor::Value::FromBool(u.contact) },
		{ "self", cbor::Value::FromBool(u.self) },
		{ "status", cbor::Value::FromText(u.status) },
		{ "last_seen", cbor::Value::FromInt(u.lastSeen) },
		{ "has_photo", cbor::Value::FromBool(u.hasPhoto) },
	});
}

cbor::Value ChannelToCbor(const ChannelInfo &c) {
	return cbor::Value::FromMap({
		{ "id", cbor::Value::FromInt(c.id) },
		{ "title", cbor::Value::FromText(c.title) },
		{ "username", cbor::Value::FromText(c.username) },
		{ "type", cbor::Value::FromText(c.type) },
		{ "about", cbor::Value::FromText(c.about) },
		{ "members", cbor::Value::FromInt(c.members) },
		{ "verified", cbor::Value::FromBool(c.verified) },
		{ "scam", cbor::Value::FromBool(c.scam) },
		{ "fake", cbor::Value::FromBool(c.fake) },
		{ "has_photo", cbor::Value::FromBool(c.hasPhoto) },
	});
}

cbor::Value MediaToCbor(const Media &m) {
	return cbor::Value::FromMap({
		{ "kind", cbor::Value::FromText(m.kind) },
		{ "mime", cbor::Value::FromText(m.mime) },
		{ "name", cbor::Value::FromText(m.name) },
		{ "bytes", cbor::Value::FromBytes(m.bytes) },
		{ "deleted", cbor::Value::FromBool(m.deleted) },
	});
}

cbor::Value ErrOrOk(const std::string &err) {
	return err.empty() ? api::Ok() : api::Fail(err);
}

std::vector<int64_t> IntArrayOf(const cbor::Value &args, std::string_view key) {
	auto out = std::vector<int64_t>();
	if (const auto *arr = args.find(key); arr && arr->asArray()) {
		for (const auto &v : *arr->asArray()) {
			if (const auto n = v.asInt()) out.push_back(*n);
		}
	}
	return out;
}

} // namespace

HostCallbacks::HostCallbacks(std::shared_ptr<fgpl::ManagerServices> services)
: _services(std::move(services)) {
}

HostCallbacks::~HostCallbacks() = default;

rust::Vec<uint8_t> HostCallbacks::on_data_op(
		rust::Str account,
		rust::Str op,
		rust::Slice<const uint8_t> args_cbor) const {
	if (!_services) return EncodeResp(api::Fail(api::error::kUnavailable));
	const auto acc = std::string(account.data(), account.size());
	const auto opStr = std::string_view(op.data(), op.size());
	auto *dp = _services->dataFor ? _services->dataFor(acc) : _services->data;
	if (!dp) return EncodeResp(api::Fail(api::error::kUnavailable));

	auto decoded = cbor::Decode(std::span<const uint8_t>(args_cbor.data(), args_cbor.size()));
	const auto args = decoded.ok() ? std::move(decoded.value()) : cbor::Value();

	if (opStr == "chats.list") {
		auto arr = cbor::Array();
		for (const auto &c : dp->chats(size_t(std::max<int64_t>(1, IntOf(args, "limit", 100))))) {
			arr.push_back(ChatToCbor(c));
		}
		return EncodeResp(api::Ok(cbor::Value::FromArray(std::move(arr))));
	}
	if (opStr == "chat.info") {
		const auto c = dp->chat(IntOf(args, "chat"));
		return EncodeResp(c ? api::Ok(ChatToCbor(*c)) : api::Fail(api::error::kNotFound));
	}
	if (opStr == "messages.history") {
		auto arr = cbor::Array();
		for (const auto &m : dp->history(
				IntOf(args, "chat"),
				size_t(std::max<int64_t>(1, IntOf(args, "limit", 20))),
				IntOf(args, "before"),
				IntOf(args, "topic"),
				IntOf(args, "from_user"))) {
			arr.push_back(MessageToCbor(m));
		}
		return EncodeResp(api::Ok(cbor::Value::FromArray(std::move(arr))));
	}
	if (opStr == "messages.send") {
		auto msg = OutgoingMessage{
			.chat = IntOf(args, "chat"),
			.text = TextOf(args, "text"),
			.replyTo = IntOf(args, "reply_to"),
			.topic = IntOf(args, "topic"),
			.silent = BoolOf(args, "silent"),
			.schedule = IntOf(args, "schedule"),
			.waitForServerId = BoolOf(args, "wait_for_server_id"),
		};
		if (const auto *ents = args.find("entities")) {
			if (auto parsed = ParseTextEntities(*ents)) msg.entities = std::move(*parsed);
		}
		const auto res = dp->sendMessage(msg);
		if (!res.error.empty()) return EncodeResp(api::Fail(res.error));
		auto map = cbor::Map{ { "local_id", cbor::Value::FromInt(res.localId) } };
		if (res.serverId != 0) map.push_back({ "id", cbor::Value::FromInt(res.serverId) });
		return EncodeResp(api::Ok(cbor::Value::FromMap(std::move(map))));
	}
	if (opStr == "messages.edit") {
		auto ents = std::vector<TextEntity>();
		if (const auto *e = args.find("entities")) {
			if (auto parsed = ParseTextEntities(*e)) ents = std::move(*parsed);
		}
		return EncodeResp(ErrOrOk(dp->edit(
			IntOf(args, "chat"), IntOf(args, "id"), TextOf(args, "text"), ents)));
	}
	if (opStr == "messages.delete") {
		return EncodeResp(ErrOrOk(dp->remove(
			IntOf(args, "chat"), IntArrayOf(args, "ids"), BoolOf(args, "everyone"))));
	}
	if (opStr == "messages.react") {
		const auto rk = ReactionKind{
			.emoji = TextOf(args, "emoji"),
			.customEmoji = IntOf(args, "custom_emoji"),
			.paid = BoolOf(args, "paid"),
		};
		return EncodeResp(ErrOrOk(dp->react(IntOf(args, "chat"), IntOf(args, "id"), rk)));
	}
	if (opStr == "messages.forward") {
		return EncodeResp(ErrOrOk(dp->forward(
			IntOf(args, "from"),
			IntArrayOf(args, "ids"),
			IntOf(args, "to"),
			BoolOf(args, "silent"))));
	}
	if (opStr == "messages.search") {
		auto arr = cbor::Array();
		for (const auto &m : dp->search(
				IntOf(args, "chat"),
				TextOf(args, "query"),
				size_t(std::max<int64_t>(1, IntOf(args, "limit", 20))))) {
			arr.push_back(MessageToCbor(m));
		}
		return EncodeResp(api::Ok(cbor::Value::FromArray(std::move(arr))));
	}
	if (opStr == "messages.get") {
		const auto res = dp->message(IntOf(args, "chat"), IntOf(args, "id"));
		return EncodeResp(res.ok() ? api::Ok(MessageToCbor(res.value())) : api::Fail(res.error()));
	}
	if (opStr == "messages.pinned") {
		const auto res = dp->pinnedMessages(
			IntOf(args, "chat"), size_t(std::max<int64_t>(1, IntOf(args, "limit", 20))));
		if (!res.ok()) return EncodeResp(api::Fail(res.error()));
		auto arr = cbor::Array();
		for (const auto &m : res.value()) arr.push_back(MessageToCbor(m));
		return EncodeResp(api::Ok(cbor::Value::FromArray(std::move(arr))));
	}
	if (opStr == "messages.scheduled") {
		const auto res = dp->scheduledMessages(IntOf(args, "chat"));
		if (!res.ok()) return EncodeResp(api::Fail(res.error()));
		auto arr = cbor::Array();
		for (const auto &m : res.value()) arr.push_back(MessageToCbor(m));
		return EncodeResp(api::Ok(cbor::Value::FromArray(std::move(arr))));
	}
	if (opStr == "messages.scheduled_delete") {
		return EncodeResp(ErrOrOk(dp->deleteScheduled(
			IntOf(args, "chat"), IntArrayOf(args, "ids"))));
	}
	if (opStr == "messages.pin" || opStr == "messages.unpin") {
		return EncodeResp(ErrOrOk(dp->pinMessage(
			IntOf(args, "chat"),
			IntOf(args, "id"),
			opStr == "messages.pin",
			BoolOf(args, "silent"))));
	}
	if (opStr == "messages.set_display") {
		const auto *t = args.find("text");
		auto textOpt = (t && t->asText()) ? std::make_optional(*t->asText()) : std::nullopt;
		auto ents = std::vector<TextEntity>();
		if (const auto *e = args.find("entities")) {
			if (auto parsed = ParseTextEntities(*e)) ents = std::move(*parsed);
		}
		return EncodeResp(ErrOrOk(dp->setDisplay(
			TextOf(args, "plugin"), IntOf(args, "chat"), IntOf(args, "id"), textOpt, ents)));
	}
	if (opStr == "chats.mark_read") {
		return EncodeResp(ErrOrOk(dp->markRead(IntOf(args, "chat"))));
	}
	if (opStr == "chats.action") {
		return EncodeResp(ErrOrOk(dp->chatAction(
			IntOf(args, "chat"), IntOf(args, "topic"), TextOf(args, "kind"))));
	}
	if (opStr == "chats.mute") {
		return EncodeResp(ErrOrOk(dp->muteChat(IntOf(args, "chat"), IntOf(args, "seconds"))));
	}
	if (opStr == "chats.archive") {
		return EncodeResp(ErrOrOk(dp->archiveChat(IntOf(args, "chat"), BoolOf(args, "archived", true))));
	}
	if (opStr == "chats.pin") {
		return EncodeResp(ErrOrOk(dp->pinChat(IntOf(args, "chat"), BoolOf(args, "pinned", true))));
	}
	if (opStr == "chats.ban" || opStr == "chats.unban") {
		return EncodeResp(ErrOrOk(dp->moderate(
			IntOf(args, "chat"), IntOf(args, "user"), opStr == "chats.ban")));
	}
	if (opStr == "chats.members" || opStr == "chats.admins") {
		const auto res = dp->members(
			IntOf(args, "chat"),
			opStr == "chats.admins" ? "admins" : TextOf(args, "kind"),
			TextOf(args, "query"),
			size_t(std::max<int64_t>(0, IntOf(args, "offset"))),
			size_t(std::max<int64_t>(1, IntOf(args, "limit", 50))));
		if (!res.ok()) return EncodeResp(api::Fail(res.error()));
		auto arr = cbor::Array();
		for (const auto &m : res.value()) {
			arr.push_back(cbor::Value::FromMap({
				{ "id", cbor::Value::FromInt(m.id) },
				{ "name", cbor::Value::FromText(m.name) },
				{ "username", cbor::Value::FromText(m.username) },
				{ "role", cbor::Value::FromText(m.role) },
				{ "bot", cbor::Value::FromBool(m.bot) },
			}));
		}
		return EncodeResp(api::Ok(cbor::Value::FromArray(std::move(arr))));
	}
	if (opStr == "account.info") {
		const auto a = dp->account();
		return EncodeResp(api::Ok(cbor::Value::FromMap({
			{ "id", cbor::Value::FromInt(a.id) },
			{ "name", cbor::Value::FromText(a.name) },
			{ "username", cbor::Value::FromText(a.username) },
			{ "premium", cbor::Value::FromBool(a.premium) },
			{ "phone", cbor::Value::FromText(a.phone) },
		})));
	}
	if (opStr == "time.now") {
		return EncodeResp(api::Ok(cbor::Value::FromInt(dp->serverTime())));
	}
	if (opStr == "stars.balance") {
		return EncodeResp(api::Ok(cbor::Value::FromInt(dp->stars())));
	}
	if (opStr == "users.info") {
		const auto u = dp->user(IntOf(args, "user"));
		return EncodeResp(u ? api::Ok(UserToCbor(*u)) : api::Fail(api::error::kNotFound));
	}
	if (opStr == "users.resolve") {
		const auto res = dp->resolveUser(TextOf(args, "username"));
		return EncodeResp(res.ok() ? api::Ok(UserToCbor(res.value())) : api::Fail(res.error()));
	}
	if (opStr == "users.block" || opStr == "users.unblock") {
		return EncodeResp(ErrOrOk(dp->blockUser(IntOf(args, "user"), opStr == "users.block")));
	}
	if (opStr == "channels.info") {
		const auto res = dp->channel(IntOf(args, "channel"));
		return EncodeResp(res.ok() ? api::Ok(ChannelToCbor(res.value())) : api::Fail(res.error()));
	}
	if (opStr == "channels.resolve") {
		const auto res = dp->resolveChannel(TextOf(args, "username"));
		return EncodeResp(res.ok() ? api::Ok(ChannelToCbor(res.value())) : api::Fail(res.error()));
	}
	if (opStr == "users.photo" || opStr == "channels.photo") {
		const auto res = dp->peerPhoto(
			IntOf(args, opStr == "users.photo" ? "user" : "channel"),
			opStr == "channels.photo",
			size_t(std::max<int64_t>(1024, IntOf(args, "max_bytes", 2 << 20))));
		return EncodeResp(res.ok() ? api::Ok(MediaToCbor(res.value())) : api::Fail(res.error()));
	}
	if (opStr == "contacts.list") {
		auto arr = cbor::Array();
		for (const auto &c : dp->contacts(size_t(std::max<int64_t>(1, IntOf(args, "limit", 200))))) {
			arr.push_back(cbor::Value::FromMap({
				{ "id", cbor::Value::FromInt(c.id) },
				{ "name", cbor::Value::FromText(c.name) },
				{ "username", cbor::Value::FromText(c.username) },
				{ "phone", cbor::Value::FromText(c.phone) },
			}));
		}
		return EncodeResp(api::Ok(cbor::Value::FromArray(std::move(arr))));
	}
	if (opStr == "contacts.add") {
		return EncodeResp(ErrOrOk(dp->addContact(
			IntOf(args, "user"), TextOf(args, "first_name"), TextOf(args, "last_name"))));
	}
	if (opStr == "folders.list") {
		auto arr = cbor::Array();
		for (const auto &f : dp->folders()) {
			auto ids = cbor::Array();
			for (const auto id : f.chats) ids.push_back(cbor::Value::FromInt(id));
			arr.push_back(cbor::Value::FromMap({
				{ "id", cbor::Value::FromInt(f.id) },
				{ "title", cbor::Value::FromText(f.title) },
				{ "chats", cbor::Value::FromArray(std::move(ids)) },
			}));
		}
		return EncodeResp(api::Ok(cbor::Value::FromArray(std::move(arr))));
	}
	if (opStr == "folders.add_chat" || opStr == "folders.remove_chat") {
		return EncodeResp(ErrOrOk(dp->changeFolder(
			IntOf(args, "folder"), IntOf(args, "chat"), opStr == "folders.add_chat")));
	}
	if (opStr == "settings.read") {
		const auto s = dp->settings();
		return EncodeResp(api::Ok(cbor::Value::FromMap({
			{ "language", cbor::Value::FromText(s.language) },
			{ "theme", cbor::Value::FromText(s.theme) },
			{ "streamer_mode", cbor::Value::FromBool(s.streamerMode) },
		})));
	}
	if (opStr == "settings.set") {
		auto ch = SettingsChange();
		if (const auto *th = args.find("theme"); th && th->asText()) ch.theme = *th->asText();
		if (const auto *sm = args.find("streamer_mode"); sm && sm->asBool()) {
			ch.streamerMode = *sm->asBool();
		}
		return EncodeResp(ErrOrOk(dp->changeSettings(ch)));
	}
	if (opStr == "ghost.get") {
		const auto res = dp->ghostState();
		if (!res.ok()) return EncodeResp(api::Fail(res.error()));
		const auto &g = res.value();
		return EncodeResp(api::Ok(cbor::Value::FromMap({
			{ "active", cbor::Value::FromBool(g.active) },
			{ "read_messages", cbor::Value::FromBool(g.readMessages) },
			{ "read_stories", cbor::Value::FromBool(g.readStories) },
			{ "online_packets", cbor::Value::FromBool(g.onlinePackets) },
			{ "upload_progress", cbor::Value::FromBool(g.uploadProgress) },
		})));
	}
	if (opStr == "ghost.set") {
		return EncodeResp(ErrOrOk(dp->setGhost(BoolOf(args, "enabled"))));
	}
	if (opStr == "composer.draft") {
		const auto chat = IntOf(args, "chat");
		return EncodeResp(api::Ok(cbor::Value::FromText(dp->draft(chat))));
	}
	if (opStr == "composer.set_draft") {
		auto ents = std::vector<TextEntity>();
		if (const auto *e = args.find("entities")) {
			if (auto parsed = ParseTextEntities(*e)) ents = std::move(*parsed);
		}
		const auto ok = dp->setDraftFormatted(IntOf(args, "chat"), TextOf(args, "text"), ents);
		return EncodeResp(ok ? api::Ok() : api::Fail(api::error::kFailed));
	}
	if (opStr == "composer.insert") {
		auto ents = std::vector<TextEntity>();
		if (const auto *e = args.find("entities")) {
			if (auto parsed = ParseTextEntities(*e)) ents = std::move(*parsed);
		}
		return EncodeResp(ErrOrOk(dp->composerInsertFormatted(
			IntOf(args, "chat"), TextOf(args, "text"), ents)));
	}
	if (opStr == "media.get") {
		const auto m = dp->media(
			IntOf(args, "chat"),
			IntOf(args, "id"),
			BoolOf(args, "thumbnail"),
			size_t(std::max<int64_t>(1024, IntOf(args, "max_bytes", 4 << 20))));
		return EncodeResp(m ? api::Ok(MediaToCbor(*m)) : api::Fail(api::error::kNotFound));
	}
	if (opStr == "media.list") {
		auto arr = cbor::Array();
		for (const auto &m : dp->mediaMessages(
				IntOf(args, "chat"),
				TextOf(args, "kind"),
				size_t(std::max<int64_t>(1, IntOf(args, "limit", 20))),
				IntOf(args, "before"))) {
			arr.push_back(MessageToCbor(m));
		}
		return EncodeResp(api::Ok(cbor::Value::FromArray(std::move(arr))));
	}
	if (opStr == "image.info" || opStr == "image.resize"
		|| opStr == "image.convert" || opStr == "image.crop") {
		auto req = ImageRequest{
			.op = std::string(opStr.substr(6)),
			.width = IntOf(args, "width"),
			.height = IntOf(args, "height"),
			.x = IntOf(args, "x"),
			.y = IntOf(args, "y"),
			.fit = TextOf(args, "fit"),
			.format = TextOf(args, "format"),
			.quality = IntOf(args, "quality", 90),
		};
		if (const auto *b = args.find("data"); b && b->asBytes()) req.data = *b->asBytes();
		const auto res = dp->image(req);
		if (!res.ok()) return EncodeResp(api::Fail(res.error()));
		return EncodeResp(api::Ok(cbor::Value::FromMap({
			{ "format", cbor::Value::FromText(res.value().format) },
			{ "width", cbor::Value::FromInt(res.value().width) },
			{ "height", cbor::Value::FromInt(res.value().height) },
			{ "data", cbor::Value::FromBytes(res.value().data) },
		})));
	}
	if (opStr == "ui.toast") {
		dp->toast(TextOf(args, "text"));
		return EncodeResp(api::Ok());
	}
	if (opStr == "notify.show") {
		return EncodeResp(ErrOrOk(dp->notify(TextOf(args, "title"), TextOf(args, "text"))));
	}
	if (opStr == "notify.set_rules") {
		auto rules = std::vector<NotifyRule>();
		if (const auto *arr = args.find("rules"); arr && arr->asArray()) {
			for (const auto &r : *arr->asArray()) {
				rules.push_back(NotifyRule{
					IntOf(r, "chat"), IntOf(r, "sender"), TextOf(r, "contains"),
				});
			}
		}
		return EncodeResp(ErrOrOk(dp->setNotifyRules(TextOf(args, "plugin"), std::move(rules))));
	}
	if (opStr == "clipboard.read") {
		const auto text = dp->clipboardRead();
		return EncodeResp(text ? api::Ok(cbor::Value::FromText(*text)) : api::Ok());
	}
	if (opStr == "clipboard.write") {
		return EncodeResp(ErrOrOk(dp->clipboardWrite(TextOf(args, "text"))));
	}
	if (opStr == "files.pick") {
		const auto res = dp->pickFile(
			TextOf(args, "title"),
			TextOf(args, "filter"),
			size_t(std::max<int64_t>(1024, IntOf(args, "max_bytes", 10 << 20))));
		if (!res.ok()) return EncodeResp(api::Fail(res.error()));
		return EncodeResp(api::Ok(cbor::Value::FromMap({
			{ "name", cbor::Value::FromText(res.value().name) },
			{ "bytes", cbor::Value::FromBytes(res.value().bytes) },
		})));
	}
	if (opStr == "files.save") {
		cbor::Bytes bytes;
		if (const auto *b = args.find("bytes"); b && b->asBytes()) {
			bytes = *b->asBytes();
		} else if (const auto *t = args.find("text"); t && t->asText()) {
			bytes.assign(t->asText()->begin(), t->asText()->end());
		}
		return EncodeResp(ErrOrOk(dp->saveFile(TextOf(args, "name"), bytes)));
	}
	return EncodeResp(api::Fail(api::error::kUnavailable));
}

rust::Vec<uint8_t> HostCallbacks::on_transport_op(
		rust::Str plugin,
		rust::Str account,
		rust::Str op,
		rust::Slice<const uint8_t> args_cbor) const {
	if (!_services || !_services->transport) {
		return EncodeResp(api::Fail(api::error::kUnavailable));
	}
	const auto opStr = std::string_view(op.data(), op.size());
	const auto pluginStr = std::string(plugin.data(), plugin.size());
	const auto accStr = std::string(account.data(), account.size());
	if (opStr == "net.traffic") {
		const auto t = _services->transport->traffic(pluginStr);
		return EncodeResp(api::Ok(cbor::Value::FromMap({
			{ "received", cbor::Value::FromInt(int64_t(t.received)) },
			{ "sent", cbor::Value::FromInt(int64_t(t.sent)) },
			{ "open", cbor::Value::FromInt(t.open) },
		})));
	}
	if (opStr == "net.fetch") {
		auto decoded = cbor::Decode(std::span<const uint8_t>(args_cbor.data(), args_cbor.size()));
		const auto args = decoded.ok() ? std::move(decoded.value()) : cbor::Value();
		auto req = FetchRequest{
			.owner = NetOwner{ pluginStr, accStr },
			.method = TextOf(args, "method"),
			.url = TextOf(args, "url"),
			.host = TextOf(args, "host"),
			.port = int(IntOf(args, "port", 443)),
			.timeoutMs = int(IntOf(args, "timeout", 10000)),
			.maxResponseBytes = size_t(4) << 20,
			.local = BoolOf(args, "local"),
		};
		if (const auto *hdrs = args.find("headers"); hdrs && hdrs->asArray()) {
			for (const auto &pair : *hdrs->asArray()) {
				if (const auto *p = pair.asArray(); p && p->size() >= 2 && (*p)[0].asText() && (*p)[1].asText()) {
					req.headers.emplace_back(*(*p)[0].asText(), *(*p)[1].asText());
				}
			}
		}
		if (const auto *b = args.find("body"); b && b->asBytes()) req.body = *b->asBytes();
		const auto res = _services->transport->fetch(req);
		if (!res.ok()) {
			return EncodeResp(api::Fail(res.error().code, res.error().message));
		}
		auto hdrArr = cbor::Array();
		for (const auto &[k, v] : res.value().headers) {
			hdrArr.push_back(cbor::Value::FromArray({
				cbor::Value::FromText(k),
				cbor::Value::FromText(v),
			}));
		}
		return EncodeResp(api::Ok(cbor::Value::FromMap({
			{ "status", cbor::Value::FromInt(res.value().status) },
			{ "headers", cbor::Value::FromArray(std::move(hdrArr)) },
			{ "body", cbor::Value::FromBytes(res.value().body) },
		})));
	}
	return EncodeResp(api::Fail(api::error::kUnavailable));
}

bool HostCallbacks::on_ui_op(
		rust::Str plugin,
		rust::Str account,
		rust::Str kind,
		rust::Slice<const uint8_t> payload_cbor) const {
	if (!_services) return false;
	const auto pid = std::string(plugin.data(), plugin.size());
	const auto acc = std::string(account.data(), account.size());
	const auto kindStr = std::string_view(kind.data(), kind.size());
	auto decoded = cbor::Decode(std::span<const uint8_t>(payload_cbor.data(), payload_cbor.size()));
	const auto payload = decoded.ok() ? std::move(decoded.value()) : cbor::Value();

	if (kindStr == "ui.settings.set" && _services->settingsPage) {
		if (const auto *page = payload.find("page")) {
			_services->settingsPage(pid, acc, *page);
			return true;
		}
	} else if (kindStr == "ui.open_settings" && _services->openSettings) {
		_services->openSettings(pid, acc);
		return true;
	} else if ((kindStr == "ui.dialog.show" || kindStr == "ui.dialog.close") && _services->dialog) {
		const auto *page = (kindStr == "ui.dialog.show") ? payload.find("page") : nullptr;
		_services->dialog(pid, acc, page);
		return true;
	} else if ((kindStr == "ui.window.show" || kindStr == "ui.window.update"
			|| kindStr == "ui.window.close") && _services->window) {
		const auto *page = (kindStr != "ui.window.close") ? payload.find("page") : nullptr;
		const auto mode = TextOf(payload, "mode");
		_services->window(
			pid, acc, TextOf(payload, "id"), mode.empty() ? "window" : mode, page);
		return true;
	} else if ((kindStr == "badges.set" || kindStr == "badges.clear") && _services->badges) {
		const auto *items = (kindStr == "badges.set") ? payload.find("items") : nullptr;
		_services->badges(pid, acc, IntOf(payload, "user"), items);
		return true;
	} else if (kindStr == "toast") {
		auto *dp = _services->dataFor ? _services->dataFor(acc) : _services->data;
		if (dp && !TextOf(payload, "id").empty()) {
			dp->toastAction(ToastAction{
				.plugin = pid,
				.title = TextOf(payload, "title"),
				.text = TextOf(payload, "text"),
				.id = TextOf(payload, "id"),
				.label = TextOf(payload, "label"),
				.undo = BoolOf(payload, "undo"),
				.seconds = int(IntOf(payload, "seconds", 5)),
			});
			return true;
		}
	}
	return false;
}

void HostCallbacks::on_stopped(rust::Str plugin, rust::Str account) const {
	if (_services && _services->stopped) {
		_services->stopped(
			std::string(plugin.data(), plugin.size()),
			std::string(account.data(), account.size()));
	}
}

} // namespace ffi

// --- PluginManager ---

namespace {

ffi::FfiManagerInit MakeManagerInit(const ManagerConfig &cfg) {
	auto privs = rust::Vec<rust::String>();
	for (const auto &p : cfg.privateFolders) {
		privs.push_back(rust::String(os::PathToUtf8(p)));
	}
	return ffi::FfiManagerInit{
		.root = rust::String(os::PathToUtf8(cfg.root)),
		.host_path = rust::String(cfg.host.path),
		.executable_fd = static_cast<ptrdiff_t>(cfg.host.executableFd),
		.address_space_mb = cfg.host.addressSpaceMb,
		.reservation_mb = cfg.host.reservationMb,
		.app_version = rust::String(cfg.environment.app.text()),
		.premium = cfg.environment.premium,
		.python_wasm = rust::String(os::PathToUtf8(cfg.python.wasm)),
		.python_library = rust::String(os::PathToUtf8(cfg.python.library)),
		.python_sdk = rust::String(os::PathToUtf8(cfg.python.sdk)),
		.python_hash = rust::String(cfg.python.expectedHash),
		.private_folders = std::move(privs),
	};
}

} // namespace

struct PluginManager::Impl {
	std::shared_ptr<ManagerServices> services;
	rust::Box<ffi::RustPluginManager> rust;
	ManagerConfig config;
	std::mutex wakeMutex;
	std::condition_variable wakeCv;
	bool woken = false;
	int64_t nextTicket = 1;

	explicit Impl(ManagerConfig cfg)
	: services(std::make_shared<ManagerServices>(cfg.services))
	, rust(ffi::ffi_new_manager(
		MakeManagerInit(cfg),
		std::make_unique<ffi::HostCallbacks>(services)))
	, config(std::move(cfg)) {
	}
};

PluginManager::PluginManager(ManagerConfig config)
: _impl(std::make_unique<Impl>(std::move(config))) {
}

PluginManager::~PluginManager() = default;

Result<InstallReport, InstallFailure> PluginManager::install(
		std::span<const uint8_t> archive,
		const InstallOptions &options) {
	const auto out = _impl->rust->install(
		ToSlice(archive),
		options.allowDowngrade,
		options.acceptUnsigned,
		options.acceptNewPublisher,
		options.allowReserved);
	if (!out.ok) {
		auto fail = InstallFailure{ static_cast<InstallError>(out.error_code), {} };
		for (const auto &d : out.details) fail.details.push_back(FromRust(d));
		return fail;
	}
	auto report = InstallReport{
		.id = FromRust(out.id),
		.version = FromRust(out.version),
		.updated = out.updated,
		.signedPackage = out.signed_package,
		.publisher = FromRust(out.publisher),
	};
	for (const auto &r : out.new_requests) report.newRequests.push_back(FromRust(r));
	return report;
}

bool PluginManager::uninstall(const std::string &id, bool removeData) {
	return _impl->rust->uninstall(ToStr(id), removeData);
}

bool PluginManager::setEnabled(const std::string &id, bool enabled) {
	return _impl->rust->set_enabled(ToStr(id), enabled);
}

bool PluginManager::start(const std::string &id) {
	return _impl->rust->start(ToStr(id));
}

bool PluginManager::grant(
		const std::string &id,
		const std::string &account,
		const GrantDecision &decision) {
	const auto perms = ToRustStrings(decision.granted);
	auto chatVec = std::vector<int64_t>();
	if (decision.chats) {
		chatVec.assign(decision.chats->begin(), decision.chats->end());
	}
	return _impl->rust->grant(
		ToStr(id),
		ToStr(account),
		rust::Slice<const rust::String>(perms.data(), perms.size()),
		decision.chats.has_value(),
		rust::Slice<const int64_t>(chatVec.data(), chatVec.size()),
		ToStr(decision.folder));
}

std::optional<GrantDecision> PluginManager::grants(
		const std::string &id,
		const std::string &account) const {
	return snapshot().grantsOf(id, account);
}

void PluginManager::claimChats(const std::string &account) {
	_impl->rust->claim_chats(ToStr(account));
}

std::vector<PluginInfo> PluginManager::list() const {
	return snapshot().plugins;
}

std::shared_ptr<const Manifest> PluginManager::manifest(const std::string &id) const {
	return snapshot().manifest(id);
}

std::vector<Contribution> PluginManager::contributions(
		const std::string &account,
		const std::string &language) const {
	return snapshot().contributions(account, language);
}

bool PluginManager::send(
		const std::string &id,
		const std::string &account,
		const cbor::Value &event) {
	cbor::Bytes encoded;
	if (!cbor::Encode(event, encoded)) return false;
	return _impl->rust->send_cbor(ToStr(id), ToStr(account), ToSlice(encoded));
}

std::vector<std::string> PluginManager::log(const std::string &id) const {
	return snapshot().log(id);
}

void PluginManager::clearLog(const std::string &id) {
	_impl->rust->clear_log(ToStr(id));
}

void PluginManager::onLock() { _impl->rust->on_lock(); }
void PluginManager::onUnlock() { _impl->rust->on_unlock(); }
void PluginManager::onLogout(const std::string &account) { _impl->rust->on_logout(ToStr(account)); }
void PluginManager::setHidden(bool hidden) { _impl->rust->set_hidden(hidden); }

DispatchReport PluginManager::dispatch(const std::string &account, const cbor::Value &event) {
	cbor::Bytes encoded;
	if (!cbor::Encode(event, encoded)) return {};
	const auto r = _impl->rust->dispatch_cbor(ToStr(account), ToSlice(encoded));
	return DispatchReport{ r.queued, r.skipped, r.dropped, r.started, r.delivered, r.failed };
}

DispatchReport PluginManager::dispatchAndWait(
		const std::string &account,
		const cbor::Value &event,
		int) {
	return dispatch(account, event);
}

DispatchReport PluginManager::startEnabled(const std::string &account) {
	const auto r = _impl->rust->start_enabled(ToStr(account));
	return DispatchReport{ r.queued, r.skipped, r.dropped, r.started, r.delivered, r.failed };
}

OutgoingResult PluginManager::transformOutgoing(
		const std::string &account,
		int64_t chat,
		bool secret,
		const std::string &text,
		int) {
	const auto r = _impl->rust->transform_outgoing(ToStr(account), chat, secret, ToStr(text));
	return OutgoingResult{
		.blocked = r.blocked,
		.dropped = r.dropped,
		.text = FromRust(r.text),
		.plugin = FromRust(r.plugin),
		.reason = FromRust(r.reason),
	};
}

void PluginManager::transformOutgoingAsync(
		const std::string &account,
		int64_t chat,
		bool secret,
		const std::string &text,
		int timeoutMs,
		std::function<void(OutgoingResult)> done) {
	if (done) done(transformOutgoing(account, chat, secret, text, timeoutMs));
}

void PluginManager::transformOutgoingAsync(
		const std::string &account,
		OutgoingInfo info,
		int timeoutMs,
		std::function<void(OutgoingResult)> done) {
	if (done) done(transformOutgoing(account, info.chat, info.secret, info.text, timeoutMs));
}

void PluginManager::transformIncomingAsync(
		const std::string &account,
		IncomingInfo info,
		int,
		std::function<void(IncomingResult)> done) {
	const auto r = _impl->rust->transform_incoming(
		ToStr(account), info.chat, info.secret, ToStr(info.text), info.service, info.edited);
	if (done) {
		done(IncomingResult{
			.hidden = r.hidden,
			.silenced = r.silenced,
			.text = r.has_text ? std::make_optional(FromRust(r.text)) : std::nullopt,
			.plugin = FromRust(r.plugin),
			.reason = FromRust(r.reason),
		});
	}
}

Result<cbor::Bytes, std::string> PluginManager::exportSettings(const std::string &id) {
	const auto res = _impl->rust->export_settings(ToStr(id));
	if (!res.ok) return FromRust(res.error);
	return cbor::Bytes(res.bytes.begin(), res.bytes.end());
}

Result<size_t, std::string> PluginManager::importSettings(
		const std::string &id,
		std::span<const uint8_t> data) {
	const auto n = _impl->rust->import_settings(ToStr(id), ToSlice(data));
	if (n < 0) return std::string("failed to import settings");
	return size_t(n);
}

void PluginManager::translateAsync(
		const std::string &account,
		const std::string &plugin,
		TranslateRequest request,
		int,
		std::function<void(TranslateResult)> done) {
	auto items = rust::Vec<rust::String>();
	for (const auto &s : request.items) items.push_back(rust::String(s));
	const auto out = _impl->rust->translate(
		ToStr(account),
		ToStr(plugin),
		ToStr(request.to),
		rust::Slice<const rust::String>(items.data(), items.size()));
	if (done) {
		auto res = TranslateResult{ .error = FromRust(out.error) };
		for (const auto &s : out.items) res.items.push_back(FromRust(s));
		done(std::move(res));
	}
}

int64_t PluginManager::aiAsync(
		const std::string &account,
		const std::string &plugin,
		AiRequest request,
		int,
		std::function<void(AiResult)> done) {
	const auto ticket = _impl->nextTicket++;
	const auto ffiReq = ffi::FfiAiRequest{
		.text = rust::String(request.text),
		.translate_to = rust::String(request.translateTo),
		.tone = rust::String(request.tone),
		.prompt = rust::String(request.prompt),
		.proofread = request.proofread,
		.emojify = request.emojify,
	};
	const auto out = _impl->rust->ai(ToStr(account), ToStr(plugin), ffiReq);
	if (done) {
		done(AiResult{ .error = FromRust(out.error), .text = FromRust(out.text) });
	}
	return ticket;
}

void PluginManager::cancelAi(int64_t) {}

int64_t PluginManager::transcribeAsync(
		const std::string &account,
		const std::string &plugin,
		TranscribeRequest request,
		int,
		std::function<void(TranscribeResult)> done) {
	const auto ticket = _impl->nextTicket++;
	const auto out = _impl->rust->transcribe(
		ToStr(account),
		ToStr(plugin),
		request.chat,
		request.message,
		request.duration,
		request.video);
	if (done) {
		done(TranscribeResult{ .error = FromRust(out.error), .text = FromRust(out.text) });
	}
	return ticket;
}

void PluginManager::cancelTranscribe(int64_t) {}

ManagerSnapshot PluginManager::snapshot() const {
	auto snap = ManagerSnapshot();
	snap.environment = _impl->config.environment;
	const auto bytes = _impl->rust->snapshot_cbor();
	auto decoded = cbor::Decode(std::span<const uint8_t>(bytes.data(), bytes.size()));
	if (!decoded.ok()) return snap;
	const auto &doc = decoded.value();
	snap.loaded = BoolOf(doc, "loaded", true);
	snap.locked = BoolOf(doc, "locked");
	snap.hidden = BoolOf(doc, "hidden");
	if (const auto *list = doc.find("plugins"); list && list->asArray()) {
		for (const auto &p : *list->asArray()) {
			auto info = PluginInfo();
			info.id = TextOf(p, "id");
			info.name = TextOf(p, "name");
			info.version = TextOf(p, "version");
			info.enabled = BoolOf(p, "enabled");
			info.signedPackage = BoolOf(p, "signed");
			info.publisher = TextOf(p, "publisher");
			info.disabledReason = TextOf(p, "disabledReason");
			info.lastFailure = TextOf(p, "lastFailure");
			info.status = static_cast<PluginStatus>(IntOf(p, "status"));
			info.stats.events = uint64_t(IntOf(p, "events"));
			info.stats.failures = uint64_t(IntOf(p, "failures"));
			info.stats.cpuMs = uint64_t(IntOf(p, "cpuMs"));
			info.stats.memoryBytes = uint64_t(IntOf(p, "memoryBytes"));
			snap.plugins.push_back(std::move(info));
		}
	}
	if (const auto *manifests = doc.find("manifests"); manifests && manifests->asMap()) {
		for (const auto &entry : *manifests->asMap()) {
			snap.manifests[entry.key] = std::make_shared<const Manifest>(
				ManifestFromCbor(entry.value));
		}
	}
	if (const auto *grantsMap = doc.find("grants"); grantsMap && grantsMap->asMap()) {
		for (const auto &entry : *grantsMap->asMap()) {
			auto sg = StoredGrant();
			if (const auto *g = entry.value.find("granted"); g && g->asArray()) {
				for (const auto &p : *g->asArray()) {
					if (const auto *s = p.asText()) sg.granted.insert(*s);
				}
			}
			sg.selectedChats = BoolOf(entry.value, "selectedChats");
			sg.folder = TextOf(entry.value, "folder");
			if (const auto *cm = entry.value.find("chats"); cm && cm->asMap()) {
				for (const auto &accEntry : *cm->asMap()) {
					auto &set = sg.chats[accEntry.key];
					if (const auto *arr = accEntry.value.asArray()) {
						for (const auto &idVal : *arr) {
							if (const auto id = idVal.asInt()) set.insert(*id);
						}
					}
				}
			}
			snap.grants[entry.key] = std::move(sg);
		}
	}
	if (const auto *wanted = doc.find("wantedEvents"); wanted && wanted->asArray()) {
		for (const auto &e : *wanted->asArray()) {
			if (const auto *s = e.asText()) snap.wantedEvents.insert(*s);
		}
		snap.wantsEvents = !snap.wantedEvents.empty();
	}
	if (const auto *logs = doc.find("logs"); logs && logs->asMap()) {
		for (const auto &entry : *logs->asMap()) {
			auto ring = std::make_shared<LogRing>();
			ring->plugin = entry.key;
			if (const auto *arr = entry.value.asArray()) {
				for (const auto &item : *arr) {
					ring->lines.push_back(LogLine{
						.unixMs = IntOf(item, "unixMs"),
						.text = TextOf(item, "text"),
						.fromApp = BoolOf(item, "fromApp"),
					});
				}
			}
			snap.logs[entry.key] = std::move(ring);
		}
	}
	return snap;
}

int PluginManager::pump() { return _impl->rust->pump(); }
bool PluginManager::drain(int) { return true; }

void PluginManager::waitForWork(int timeoutMs, const std::function<bool()> &ready) {
	auto lock = std::unique_lock(_impl->wakeMutex);
	_impl->wakeCv.wait_for(
		lock,
		std::chrono::milliseconds(std::max(1, timeoutMs)),
		[&] { return _impl->woken || (ready && ready()); });
	_impl->woken = false;
}

void PluginManager::wake() {
	{
		const auto lock = std::scoped_lock(_impl->wakeMutex);
		_impl->woken = true;
	}
	_impl->wakeCv.notify_all();
}

void PluginManager::shutdown() { _impl->rust->shutdown(); }

size_t PluginManager::runningCount() const {
	size_t n = 0;
	for (const auto &p : snapshot().plugins) {
		if (p.status == PluginStatus::Running) ++n;
	}
	return n;
}

bool PluginManager::wantsEvents(const char *event) const {
	if (!event) return snapshot().wantsEvents;
	return _impl->rust->wants_event(ToStr(event));
}

} // namespace fgpl
