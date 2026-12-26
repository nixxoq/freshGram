#pragma once

#include "fgpl/result.h"

#include <cstdint>
#include <string>

namespace fgpl::folder {

enum class Fail : uint8_t {
	Invalid,
	NotFound,
	Denied,
	Exists,
	NotEmpty,
	Limit,
	Failed,
};

[[nodiscard]] Result<std::string, Fail> CheckRoot(const std::string &path);

} // namespace fgpl::folder
