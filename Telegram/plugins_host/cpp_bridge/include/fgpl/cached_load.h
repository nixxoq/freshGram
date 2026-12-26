#pragma once

#include <array>
#include <cstdint>
#include <filesystem>

namespace fgpl {

struct CacheSettings {
	std::filesystem::path directory;
	std::array<uint8_t, 32> secret = {};
	uint64_t maxTotalBytes = uint64_t(256) << 20;
};

} // namespace fgpl
