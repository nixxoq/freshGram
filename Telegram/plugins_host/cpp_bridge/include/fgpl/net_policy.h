#pragma once

#include "fgpl/result.h"

#include <cstddef>
#include <string>
#include <string_view>

namespace fgpl::net {

struct Url {
	std::string host;
	int port = 443;
	std::string target;
	std::string text;
	bool ip = false;
	std::string scheme = "https";
	bool tls = true;
};

[[nodiscard]] Result<Url, std::string> ParseUrl(std::string_view text);
[[nodiscard]] Result<Url, std::string> ParseLocalUrl(std::string_view text);
[[nodiscard]] bool IsPublicAddress(std::string_view address);

[[nodiscard]] bool DecodeChunked(
	const std::string &raw,
	size_t &at,
	size_t maxBytes,
	std::string &out,
	bool &complete);

} // namespace fgpl::net
