#pragma once

#include "fgpl/cbor.h"
#include "fgpl/text_entity.h"

#include <chrono>
#include <cstdint>
#include <functional>
#include <optional>
#include <set>
#include <span>
#include <string>
#include <string_view>
#include <utility>
#include <vector>

namespace fgpl {

namespace api {

constexpr auto kVersion = int64_t(9);
constexpr auto kServiceChat = int64_t(777000);

namespace error {

constexpr auto kDenied = "denied";
constexpr auto kInvalid = "invalid";
constexpr auto kNotFound = "not_found";
constexpr auto kQuota = "quota";
constexpr auto kLimit = "limit";
constexpr auto kUnavailable = "unavailable";
constexpr auto kFailed = "failed";
constexpr auto kCancelled = "cancelled";

} // namespace error

[[nodiscard]] cbor::Value Ok(cbor::Value value = cbor::Value());
[[nodiscard]] cbor::Value Fail(
	std::string_view code,
	std::string_view message = {});

} // namespace api

struct NotifyRule {
	int64_t chat = 0;
	int64_t sender = 0;
	std::string contains;
};

struct Chat {
	int64_t id = 0;
	std::string title;
	std::string type;
	int64_t unread = 0;
	bool pinned = false;
	bool secret = false;
	bool archived = false;

	[[nodiscard]] bool restricted() const {
		return secret || type == "self";
	}
};

struct StickerInfo {
	int64_t id = 0;
	std::string emoji;
	std::string set;
	bool animated = false;
	bool video = false;
};

struct TextEmoji {
	int64_t offset = 0;
	int64_t length = 0;
	int64_t id = 0;
};

struct ReactionKind {
	std::string emoji;
	int64_t customEmoji = 0;
	bool paid = false;
};

struct ReactionCount {
	ReactionKind kind;
	int64_t count = 0;
	bool my = false;
};

struct ReactionEntry {
	int64_t user = 0;
	std::string name;
	ReactionKind kind;
	int64_t date = 0;
};

struct MessageButton {
	std::string text;
	std::string type;
	std::string url;
};

struct Message {
	int64_t id = 0;
	int64_t chat = 0;
	int64_t from = 0;
	int64_t date = 0;
	std::string text;
	int64_t topic = 0;
	int64_t replyTo = 0;
	bool out = false;
	bool deleted = false;
	std::string media;
	std::string fromKind;
	std::optional<StickerInfo> sticker;
	bool emojiOnly = false;
	std::vector<TextEntity> entities;
	std::vector<ReactionCount> reactions;
	std::vector<std::vector<MessageButton>> buttons;
};

struct Account {
	int64_t id = 0;
	std::string name;
	std::string username;
	bool premium = false;
	std::string phone;
};

struct Contact {
	int64_t id = 0;
	std::string name;
	std::string username;
	std::string phone;
};

struct Folder {
	int64_t id = 0;
	std::string title;
	std::vector<int64_t> chats;
};

struct AppSettings {
	std::string language;
	std::string theme;
	bool streamerMode = false;
};

struct SettingsChange {
	std::optional<std::string> theme;
	std::optional<bool> streamerMode;
};

struct Media {
	std::string kind;
	std::string mime;
	std::string name;
	cbor::Bytes bytes;
	bool deleted = false;
};

struct OutgoingMessage {
	int64_t chat = 0;
	std::string text;
	int64_t replyTo = 0;
	int64_t topic = 0;
	bool silent = false;
	int64_t schedule = 0;
	bool waitForServerId = false;
	std::vector<TextEmoji> customEmoji;
	std::vector<TextEntity> entities;
};

struct ToastAction {
	std::string plugin;
	std::string title;
	std::string text;
	std::string id;
	std::string label;
	bool undo = false;
	int seconds = 5;
};

struct SendResult {
	std::string error;
	int64_t localId = 0;
	int64_t serverId = 0;
};

struct OutgoingMedia {
	OutgoingMessage message;
	std::string name;
	std::string kind;
	cbor::Bytes bytes;
	bool spoiler = false;
	int64_t duration = 0;
};

struct OutgoingMediaEdit {
	int64_t chat = 0;
	int64_t id = 0;
	std::string name;
	std::string kind;
	cbor::Bytes bytes;
	std::string caption;
	bool spoiler = false;
	std::vector<TextEntity> entities;
};

struct InlineResult {
	int64_t queryId = 0;
	std::string id;
	std::string title;
	std::string description;
	std::string text;
};

struct Member {
	int64_t id = 0;
	std::string name;
	std::string username;
	std::string role;
	bool bot = false;
};

struct OutgoingPoll {
	int64_t chat = 0;
	std::string question;
	std::vector<std::string> options;
	bool anonymous = true;
	bool multiple = false;
	bool quiz = false;
	int64_t correct = -1;
	std::string explanation;
	int64_t closePeriod = 0;
	bool silent = false;
	int64_t replyTo = 0;
	int64_t topic = 0;
};

struct GhostState {
	bool active = false;
	bool readMessages = false;
	bool readStories = false;
	bool onlinePackets = false;
	bool uploadProgress = false;
};

struct ButtonAnswer {
	std::string text;
	bool alert = false;
	std::string url;
};

struct OutgoingInline {
	int64_t chat = 0;
	int64_t queryId = 0;
	std::string resultId;
	bool silent = false;
	int64_t replyTo = 0;
	int64_t topic = 0;
};

struct UserInfo {
	int64_t id = 0;
	std::string name;
	std::string username;
	bool bot = false;
	bool premium = false;
	bool contact = false;
	bool self = false;
	std::string status;
	int64_t lastSeen = 0;
	bool hasPhoto = false;
};

struct ChannelInfo {
	int64_t id = 0;
	std::string title;
	std::string username;
	std::string type;
	std::string about;
	int64_t members = -1;
	bool verified = false;
	bool scam = false;
	bool fake = false;
	bool hasPhoto = false;
};

struct PickedFile {
	std::string name;
	cbor::Bytes bytes;
};

struct ImageRequest {
	std::string op;
	cbor::Bytes data;
	int64_t width = 0;
	int64_t height = 0;
	int64_t x = 0;
	int64_t y = 0;
	std::string fit;
	std::string format;
	int64_t quality = 90;
};

struct ImageResult {
	std::string format;
	int64_t width = 0;
	int64_t height = 0;
	cbor::Bytes data;
};

class DataProvider {
public:
	virtual ~DataProvider() = default;

	[[nodiscard]] virtual Result<ImageResult, std::string> image(const ImageRequest &) {
		return std::string(api::error::kUnavailable);
	}
	[[nodiscard]] virtual std::vector<Chat> chats(size_t limit) = 0;
	[[nodiscard]] virtual std::optional<Chat> chat(int64_t id) = 0;
	[[nodiscard]] virtual std::vector<Message> history(
		int64_t chat,
		size_t limit,
		int64_t before,
		int64_t topic,
		int64_t fromUser) = 0;
	[[nodiscard]] virtual bool takeTimedOut() { return false; }
	[[nodiscard]] virtual Account account() = 0;
	[[nodiscard]] virtual int64_t serverTime() {
		return int64_t(std::chrono::duration_cast<std::chrono::seconds>(
			std::chrono::system_clock::now().time_since_epoch()).count());
	}
	[[nodiscard]] virtual int64_t stars() = 0;
	[[nodiscard]] virtual std::string draft(int64_t chat) = 0;
	virtual bool setDraft(int64_t chat, const std::string &text) = 0;
	[[nodiscard]] virtual std::vector<TextEntity> draftEntities(int64_t) { return {}; }
	virtual bool setDraftFormatted(
			int64_t chat,
			const std::string &text,
			const std::vector<TextEntity> &) {
		return setDraft(chat, text);
	}
	virtual bool send(int64_t chat, const std::string &text) = 0;
	virtual void toast(const std::string &text) = 0;
	virtual void toastAction(const ToastAction &toast) { this->toast(toast.text); }
	[[nodiscard]] virtual std::vector<Contact> contacts(size_t) { return {}; }
	[[nodiscard]] virtual std::vector<Folder> folders() { return {}; }
	[[nodiscard]] virtual AppSettings settings() { return {}; }
	[[nodiscard]] virtual std::optional<Media> media(
			int64_t, int64_t, bool, size_t) { return std::nullopt; }
	[[nodiscard]] virtual std::optional<Media> outgoingFile(
			int64_t, uint64_t, size_t, bool, size_t) { return std::nullopt; }
	[[nodiscard]] virtual Result<Media, std::string> downloadMedia(
			int64_t, int64_t, bool, size_t,
			std::function<void(uint64_t, uint64_t)>) {
		return std::string(api::error::kUnavailable);
	}
	[[nodiscard]] virtual std::vector<Message> mediaMessages(
			int64_t, const std::string &, size_t, int64_t) { return {}; }
	[[nodiscard]] virtual SendResult sendMedia(const OutgoingMedia &) {
		return { .error = api::error::kUnavailable };
	}
	[[nodiscard]] virtual SendResult sendMessage(const OutgoingMessage &message) {
		if (message.replyTo || message.topic
			|| message.silent || message.schedule || !message.entities.empty()) {
			return { .error = api::error::kUnavailable };
		}
		return {
			.error = send(message.chat, message.text)
				? std::string()
				: std::string(api::error::kFailed),
		};
	}
	[[nodiscard]] virtual std::string editMedia(const OutgoingMediaEdit &) {
		return api::error::kUnavailable;
	}
	[[nodiscard]] virtual std::string edit(
			int64_t, int64_t, const std::string &, const std::vector<TextEntity> &) {
		return api::error::kUnavailable;
	}
	[[nodiscard]] virtual std::string setDisplay(
			const std::string &, int64_t, int64_t,
			const std::optional<std::string> &, const std::vector<TextEntity> &) {
		return api::error::kUnavailable;
	}
	[[nodiscard]] virtual std::string remove(
			int64_t, const std::vector<int64_t> &, bool) {
		return api::error::kUnavailable;
	}
	[[nodiscard]] virtual std::string react(
			int64_t, int64_t, const ReactionKind &) {
		return api::error::kUnavailable;
	}
	[[nodiscard]] virtual Result<std::vector<ReactionEntry>, std::string> reactionsList(
			int64_t, int64_t, const std::optional<ReactionKind> &, size_t) {
		return std::string(api::error::kUnavailable);
	}
	[[nodiscard]] virtual SendResult sendSticker(
			int64_t, int64_t, int64_t, int64_t, bool) {
		return { .error = api::error::kUnavailable };
	}
	[[nodiscard]] virtual std::vector<StickerInfo> stickers(
			const std::string &, size_t) { return {}; }
	[[nodiscard]] virtual std::string forward(
			int64_t, const std::vector<int64_t> &, int64_t, bool) {
		return api::error::kUnavailable;
	}
	[[nodiscard]] virtual std::string markRead(int64_t) { return api::error::kUnavailable; }
	[[nodiscard]] virtual std::string chatAction(
			int64_t, int64_t, const std::string &) { return api::error::kUnavailable; }
	[[nodiscard]] virtual std::vector<Message> search(
			int64_t, const std::string &, size_t) { return {}; }
	[[nodiscard]] virtual std::optional<UserInfo> user(int64_t) { return std::nullopt; }
	[[nodiscard]] virtual Result<UserInfo, std::string> resolveUser(const std::string &) {
		return std::string(api::error::kUnavailable);
	}
	[[nodiscard]] virtual Result<std::vector<InlineResult>, std::string> inlineQuery(
			int64_t, const std::string &, const std::string &, int64_t) {
		return std::string(api::error::kUnavailable);
	}
	[[nodiscard]] virtual SendResult sendInlineResult(const OutgoingInline &) {
		return { .error = api::error::kUnavailable };
	}
	[[nodiscard]] virtual Result<std::vector<Member>, std::string> members(
			int64_t, const std::string &, const std::string &, size_t, size_t) {
		return std::string(api::error::kUnavailable);
	}
	[[nodiscard]] virtual SendResult sendPoll(const OutgoingPoll &) {
		return { .error = api::error::kUnavailable };
	}
	[[nodiscard]] virtual Result<GhostState, std::string> ghostState() {
		return std::string(api::error::kUnavailable);
	}
	[[nodiscard]] virtual std::string setGhost(bool) { return api::error::kUnavailable; }
	[[nodiscard]] virtual Result<ButtonAnswer, std::string> pressButton(
			int64_t, int64_t, int64_t, int64_t) {
		return std::string(api::error::kUnavailable);
	}
	[[nodiscard]] virtual Result<Message, std::string> message(int64_t, int64_t) {
		return std::string(api::error::kUnavailable);
	}
	[[nodiscard]] virtual Result<std::vector<Message>, std::string> pinnedMessages(
			int64_t, size_t) {
		return std::string(api::error::kUnavailable);
	}
	[[nodiscard]] virtual Result<std::vector<Message>, std::string> scheduledMessages(int64_t) {
		return std::string(api::error::kUnavailable);
	}
	[[nodiscard]] virtual std::string deleteScheduled(
			int64_t, const std::vector<int64_t> &) { return api::error::kUnavailable; }
	[[nodiscard]] virtual std::string pinMessage(
			int64_t, int64_t, bool, bool) { return api::error::kUnavailable; }
	[[nodiscard]] virtual std::string muteChat(int64_t, int64_t) {
		return api::error::kUnavailable;
	}
	[[nodiscard]] virtual std::string changeFolder(int64_t, int64_t, bool) {
		return api::error::kUnavailable;
	}
	[[nodiscard]] virtual std::string changeSettings(const SettingsChange &) {
		return api::error::kUnavailable;
	}
	[[nodiscard]] virtual std::string archiveChat(int64_t, bool) {
		return api::error::kUnavailable;
	}
	[[nodiscard]] virtual std::string pinChat(int64_t, bool) {
		return api::error::kUnavailable;
	}
	[[nodiscard]] virtual std::string moderate(int64_t, int64_t, bool) {
		return api::error::kUnavailable;
	}
	[[nodiscard]] virtual std::string blockUser(int64_t, bool) {
		return api::error::kUnavailable;
	}
	[[nodiscard]] virtual std::string addContact(
			int64_t, const std::string &, const std::string &) {
		return api::error::kUnavailable;
	}
	[[nodiscard]] virtual std::string composerInsert(int64_t, const std::string &) {
		return api::error::kUnavailable;
	}
	[[nodiscard]] virtual std::string composerInsertFormatted(
			int64_t chat,
			const std::string &text,
			const std::vector<TextEntity> &) {
		return composerInsert(chat, text);
	}
	[[nodiscard]] virtual Result<Media, std::string> peerPhoto(int64_t, bool, size_t) {
		return std::string(api::error::kUnavailable);
	}
	[[nodiscard]] virtual Result<ChannelInfo, std::string> channel(int64_t) {
		return std::string(api::error::kUnavailable);
	}
	[[nodiscard]] virtual Result<ChannelInfo, std::string> resolveChannel(const std::string &) {
		return std::string(api::error::kUnavailable);
	}
	[[nodiscard]] virtual std::string notify(const std::string &, const std::string &) {
		return api::error::kUnavailable;
	}
	[[nodiscard]] virtual std::string setNotifyRules(
			const std::string &, std::vector<NotifyRule>) {
		return api::error::kUnavailable;
	}
	[[nodiscard]] virtual std::string clipboardWrite(const std::string &) {
		return api::error::kUnavailable;
	}
	[[nodiscard]] virtual std::optional<std::string> clipboardRead() {
		return std::nullopt;
	}
	[[nodiscard]] virtual Result<PickedFile, std::string> pickFile(
			const std::string &, const std::string &, size_t) {
		return std::string(api::error::kUnavailable);
	}
	[[nodiscard]] virtual std::string saveFile(const std::string &, const cbor::Bytes &) {
		return api::error::kUnavailable;
	}
};

struct NetOwner {
	std::string plugin;
	std::string account;
};

struct FetchRequest {
	NetOwner owner;
	std::string method;
	std::string url;
	std::string host;
	int port = 443;
	std::vector<std::pair<std::string, std::string>> headers;
	cbor::Bytes body;
	int timeoutMs = 10000;
	size_t maxResponseBytes = 0;
	bool local = false;
	std::function<bool(const std::string &url)> allowRedirect;
};

struct FetchResponse {
	int status = 0;
	std::vector<std::pair<std::string, std::string>> headers;
	cbor::Bytes body;
};

struct FetchError {
	std::string code;
	std::string message;
};

enum class SocketKind : uint8_t {
	Tcp,
	Udp,
	Ws,
};

struct SocketRequest {
	SocketKind kind = SocketKind::Tcp;
	std::string host;
	int port = 0;
	bool ip = false;
	bool tls = false;
	bool local = false;
	int timeoutMs = 10000;
};

struct SocketRead {
	cbor::Bytes data;
	bool closed = false;
};

struct NetTraffic {
	uint64_t received = 0;
	uint64_t sent = 0;
	int open = 0;
};

class Transport {
public:
	virtual ~Transport() = default;

	[[nodiscard]] virtual Result<FetchResponse, FetchError> fetch(
		const FetchRequest &request) = 0;
	[[nodiscard]] virtual Result<int64_t, FetchError> open(
			const NetOwner &, const SocketRequest &) {
		return FetchError{ "unavailable", "sockets are not available" };
	}
	[[nodiscard]] virtual Result<size_t, FetchError> write(
			int64_t, std::span<const uint8_t>, int) {
		return FetchError{ "unavailable", "sockets are not available" };
	}
	[[nodiscard]] virtual Result<SocketRead, FetchError> read(
			int64_t, size_t, int) {
		return FetchError{ "unavailable", "sockets are not available" };
	}
	virtual void close(int64_t) {}
	virtual void abort(const NetOwner &) {}
	[[nodiscard]] virtual NetTraffic traffic(const std::string &) { return {}; }
};

[[nodiscard]] cbor::Value MessageValue(const Message &message);

} // namespace fgpl
