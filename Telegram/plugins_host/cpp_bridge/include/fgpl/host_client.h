#pragma once

#include "fgpl/os.h"

#include <cstddef>
#include <cstdint>
#include <string>
#include <vector>

namespace fgpl {

struct HostConfig {
	std::string path;
	os::Handle executableFd = os::kNoHandle;
	bool unsandboxedTestHost = false;
	std::string selftest;
	std::vector<std::string> extraArguments;
	int addressSpaceMb = 1024;
	int reservationMb = 16;
	size_t maxLogBytes = size_t(1) << 20;
	int maxCalls = 512;
	int cpuSeconds = 0;
	int sendTimeoutMs = 5000;
	int startupTimeoutMs = 10000;
};

[[nodiscard]] inline Result<os::Handle, std::string> SealExecutable(
		const std::string &path,
		const std::string &hash) {
	return os::SealExecutable(path, hash);
}

} // namespace fgpl
