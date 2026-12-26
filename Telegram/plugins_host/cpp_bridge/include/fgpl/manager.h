#pragma once

#include "fgpl/broker.h"
#include "fgpl/cached_load.h"
#include "fgpl/host_client.h"
#include "fgpl/manifest.h"
#include "fgpl/package.h"
#include "fgpl/permissions.h"

#include <array>
#include <cstddef>
#include <cstdint>
#include <deque>
#include <filesystem>
#include <functional>
#include <map>
#include <memory>
#include <mutex>
#include <optional>
#include <set>
#include <span>
#include <string>
#include <utility>
#include <vector>

namespace fgpl {

struct LogLine {
	int64_t unixMs = 0;
	std::string text;
	bool fromApp = false;
};

struct LogRing {
	std::mutex mutex;
	std::deque<LogLine> lines;
	std::string plugin;
	std::function<void(const std::string &plugin, const LogLine &line)> sink;
};

struct PythonRuntime {
	std::filesystem::path wasm;
	std::filesystem::path library;
	std::filesystem::path sdk;
	std::string expectedHash;
	std::string version = "3.14";
};

struct ManagerServices {
	std::function<void(
		const std::string &id,
		const std::string &account,
		const cbor::Value &page)> settingsPage;
	std::function<void(
		const std::string &id,
		const std::string &account)> openSettings;
	std::function<void(
		const std::string &id,
		const std::string &account,
		const cbor::Value *page)> dialog;
	std::function<void(
		const std::string &id,
		const std::string &account,
		const std::string &window,
		const std::string &mode,
		const cbor::Value *page)> window;
	std::function<void(
		const std::string &id,
		const std::string &account,
		int64_t user,
		const cbor::Value *items)> badges;
	DataProvider *data = nullptr;
	std::function<DataProvider*(const std::string &account)> dataFor;
	Transport *transport = nullptr;
	std::function<int64_t()> clockMs;
	std::function<void(const std::string &plugin, const LogLine &line)> logSink;
	std::function<void(const std::string &plugin, const std::string &account)> stopped;
};

struct ManagerConfig {
	std::filesystem::path root;
	HostConfig host;
	PythonRuntime python;
	CacheSettings cache;
	HostEnvironment environment;
	ManagerServices services;
	std::array<uint8_t, 32> stateKey = {};
	int maxFailures = 3;
	int64_t failureWindowMs = 600000;
	size_t logLines = 200;
	size_t maxQueuedEvents = 256;
	size_t maxPendingHooks = 64;
	size_t maxQueuedBytes = size_t(256) << 20;
	int maxConcurrentStarts = 2;
	int storageFlushMs = 2000;
	std::vector<std::filesystem::path> privateFolders;
};

struct InstallOptions {
	bool allowDowngrade = false;
	bool acceptUnsigned = false;
	bool acceptNewPublisher = false;
	bool allowReserved = false;
};

enum class InstallError : uint8_t {
	Package,
	Incompatible,
	UnsignedRefused,
	PublisherChanged,
	ReservedName,
	SameVersion,
	DowngradeRefused,
	MissingDependency,
	Conflict,
	Locked,
	Io,
};

struct InstallFailure {
	InstallError error = InstallError::Io;
	std::vector<std::string> details;
};

struct InstallReport {
	std::string id;
	std::string version;
	bool updated = false;
	bool signedPackage = false;
	std::string publisher;
	std::vector<std::string> newRequests;
};

enum class PluginStatus : uint8_t {
	Stopped,
	Running,
	Disabled,
};

struct PluginStats {
	uint64_t events = 0;
	uint64_t failures = 0;
	uint64_t dropped = 0;
	uint64_t unloads = 0;
	uint64_t cpuMs = 0;
	uint64_t memoryBytes = 0;
	uint64_t netReceived = 0;
	uint64_t netSent = 0;
	int openSockets = 0;
	int running = 0;
};

struct OutgoingResult {
	bool blocked = false;
	bool dropped = false;
	std::string text;
	std::optional<std::vector<TextEntity>> entities;
	std::optional<bool> silent;
	std::optional<int64_t> schedule;
	std::optional<int64_t> replyTo;
	std::optional<int64_t> topic;
	std::string plugin;
	std::string reason;
};

struct IncomingResult {
	bool hidden = false;
	bool silenced = false;
	std::optional<std::string> text;
	std::optional<std::vector<TextEntity>> entities;
	std::string plugin;
	std::string reason;
};

enum class IncomingMode {
	None,
	Swap,
	Hold,
};

struct TranslateRequest {
	std::string to;
	std::vector<std::string> items;
};

struct TranslateResult {
	std::string error;
	std::vector<std::string> items;
	std::vector<std::vector<TextEntity>> entities;
};

struct AiRequest {
	std::string text;
	std::string translateTo;
	std::string tone;
	std::string prompt;
	bool proofread = false;
	bool emojify = false;
};

struct AiResult {
	std::string error;
	std::string text;
	std::vector<TextEntity> entities;
};

struct TranscribeRequest {
	int64_t chat = 0;
	int64_t message = 0;
	int64_t duration = 0;
	bool video = false;
};

struct TranscribeResult {
	std::string error;
	std::string text;
};

struct PluginInfo {
	std::string id;
	std::string name;
	std::string version;
	std::string previousVersion;
	bool enabled = false;
	bool pendingUpdate = false;
	bool signedPackage = false;
	std::string publisher;
	std::string disabledReason;
	std::string problem;
	PluginStatus status = PluginStatus::Stopped;
	bool onDemand = false;
	int64_t retryInMs = 0;
	std::string lastFailure;
	std::vector<PermissionRequest> requests;
	std::vector<CompatIssue> issues;
	std::string testedWith;
	bool outdated = false;
	PluginStats stats;
};

struct ContributedMenu {
	std::string surface;
	std::string id;
	std::string title;
	std::string icon;
	MenuWhen when;
	int priority = 0;
};

struct ContributedTranslator {
	bool declared = false;
	std::string name;
	std::vector<std::string> languages;
	int maxChars = 0;
};

struct ContributedAiProvider {
	bool declared = false;
	std::string name;
	int maxChars = 0;
};

struct ContributedTranscriber {
	bool declared = false;
	std::string name;
	int maxSeconds = 0;
};

struct ContributedCommand {
	std::string name;
	std::string description;
};

struct Contribution {
	std::string id;
	std::string name;
	std::vector<ContributedMenu> menus;
	std::vector<ContributedCommand> commands;
	bool settingsPage = false;
	ContributedTranslator translator;
	ContributedAiProvider aiProvider;
	ContributedTranscriber transcriber;
};

struct DispatchReport {
	int queued = 0;
	int skipped = 0;
	int dropped = 0;
	int started = 0;
	int delivered = 0;
	int failed = 0;
};

struct StoredGrant {
	std::set<std::string> granted;
	bool selectedChats = false;
	std::map<std::string, std::set<int64_t>> chats;
	std::optional<std::set<int64_t>> unclaimedChats;
	std::string folder;

	[[nodiscard]] std::optional<std::set<int64_t>> chatsOf(
		const std::string &account) const;
	[[nodiscard]] bool allows(const std::string &account, int64_t chat) const;
	[[nodiscard]] bool allowsAnywhere(int64_t chat) const;
	[[nodiscard]] GrantDecision decisionFor(const std::string &account) const;
};

struct ManagerSnapshot {
	std::vector<PluginInfo> plugins;
	std::map<std::string, std::shared_ptr<const Manifest>> manifests;
	std::map<std::string, StoredGrant> grants;
	std::map<std::string, std::shared_ptr<LogRing>> logs;
	std::map<std::string, std::shared_ptr<const cbor::Bytes>> icons;
	std::map<std::pair<std::string, std::string>, std::shared_ptr<const cbor::Bytes>> customIcons;
	HostEnvironment environment;
	bool loaded = false;
	bool wantsEvents = false;
	std::set<std::string> wantedEvents;
	bool locked = false;
	bool hidden = false;

	[[nodiscard]] const PluginInfo *plugin(const std::string &id) const;
	[[nodiscard]] std::shared_ptr<const Manifest> manifest(
		const std::string &id) const;
	[[nodiscard]] std::shared_ptr<const cbor::Bytes> icon(
		const std::string &id) const;
	[[nodiscard]] std::shared_ptr<const cbor::Bytes> customIcon(
		const std::string &id,
		const std::string &name) const;
	[[nodiscard]] std::optional<GrantDecision> grantsOf(
		const std::string &id,
		const std::string &account) const;
	[[nodiscard]] std::vector<std::string> log(const std::string &id) const;
	[[nodiscard]] std::vector<LogLine> logLines(const std::string &id) const;
	[[nodiscard]] std::vector<Contribution> contributions(
		const std::string &account,
		const std::string &language) const;
	[[nodiscard]] bool wants(const char *event) const {
		return wantedEvents.contains(event);
	}
	[[nodiscard]] bool transformsOutgoing(
		const std::string &account,
		const OutgoingInfo &info) const;
	[[nodiscard]] bool transformsOutgoing(
		const std::string &account,
		int64_t chat,
		bool secret) const;
	[[nodiscard]] IncomingMode transformsIncoming(
		const std::string &account,
		const IncomingInfo &info) const;
};

class PluginManager {
public:
	explicit PluginManager(ManagerConfig config);
	~PluginManager();

	[[nodiscard]] Result<InstallReport, InstallFailure> install(
		std::span<const uint8_t> archive,
		const InstallOptions &options = {});
	bool uninstall(const std::string &id, bool removeData);
	bool setEnabled(const std::string &id, bool enabled);
	bool start(const std::string &id);
	bool grant(
		const std::string &id,
		const std::string &account,
		const GrantDecision &decision);
	[[nodiscard]] std::optional<GrantDecision> grants(
		const std::string &id,
		const std::string &account) const;
	void claimChats(const std::string &account);

	[[nodiscard]] std::vector<PluginInfo> list() const;
	[[nodiscard]] std::shared_ptr<const Manifest> manifest(
		const std::string &id) const;
	[[nodiscard]] std::vector<Contribution> contributions(
		const std::string &account,
		const std::string &language) const;
	bool send(
		const std::string &id,
		const std::string &account,
		const cbor::Value &event);
	[[nodiscard]] std::vector<std::string> log(const std::string &id) const;
	void clearLog(const std::string &id);

	void onLock();
	void onUnlock();
	void onLogout(const std::string &account);
	void setHidden(bool hidden);

	DispatchReport dispatch(const std::string &account, const cbor::Value &event);
	DispatchReport dispatchAndWait(
		const std::string &account,
		const cbor::Value &event,
		int timeoutMs = 60000);
	DispatchReport startEnabled(const std::string &account);
	[[nodiscard]] OutgoingResult transformOutgoing(
		const std::string &account,
		int64_t chat,
		bool secret,
		const std::string &text,
		int timeoutMs = 1000);
	void transformOutgoingAsync(
		const std::string &account,
		int64_t chat,
		bool secret,
		const std::string &text,
		int timeoutMs,
		std::function<void(OutgoingResult)> done);
	void transformOutgoingAsync(
		const std::string &account,
		OutgoingInfo info,
		int timeoutMs,
		std::function<void(OutgoingResult)> done);
	void transformIncomingAsync(
		const std::string &account,
		IncomingInfo info,
		int timeoutMs,
		std::function<void(IncomingResult)> done);

	[[nodiscard]] Result<cbor::Bytes, std::string> exportSettings(
		const std::string &id);
	[[nodiscard]] Result<size_t, std::string> importSettings(
		const std::string &id,
		std::span<const uint8_t> data);

	void translateAsync(
		const std::string &account,
		const std::string &plugin,
		TranslateRequest request,
		int timeoutMs,
		std::function<void(TranslateResult)> done);

	int64_t aiAsync(
		const std::string &account,
		const std::string &plugin,
		AiRequest request,
		int timeoutMs,
		std::function<void(AiResult)> done);
	void cancelAi(int64_t ticket);

	int64_t transcribeAsync(
		const std::string &account,
		const std::string &plugin,
		TranscribeRequest request,
		int timeoutMs,
		std::function<void(TranscribeResult)> done);
	void cancelTranscribe(int64_t ticket);

	[[nodiscard]] ManagerSnapshot snapshot() const;

	int pump();
	bool drain(int timeoutMs = 60000);
	void waitForWork(int timeoutMs, const std::function<bool()> &ready);
	void wake();
	void shutdown();

	[[nodiscard]] bool stateWasTampered() const { return false; }
	[[nodiscard]] bool saveFailed() const { return false; }
	[[nodiscard]] size_t runningCount() const;
	[[nodiscard]] bool wantsEvents(const char *event = nullptr) const;

private:
	struct Impl;
	std::unique_ptr<Impl> _impl;
};

} // namespace fgpl
