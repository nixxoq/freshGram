#pragma once

#include "fgpl/result.h"

#include <cstdint>
#include <filesystem>
#include <string>
#include <string_view>

namespace fgpl::os {

using Handle = intptr_t;
constexpr auto kNoHandle = Handle(-1);

#ifdef _WIN32
inline constexpr auto kHostFileName = "fgpl_plugin_host.exe";
#else // _WIN32
inline constexpr auto kHostFileName = "fgpl_plugin_host";
#endif // _WIN32

[[nodiscard]] std::filesystem::path PathFromUtf8(std::string_view text);
[[nodiscard]] std::string PathToUtf8(const std::filesystem::path &path);
[[nodiscard]] std::filesystem::path ResolveCurrent(
	const std::filesystem::path &root);

[[nodiscard]] Result<Handle, std::string> SealExecutable(
	const std::string &path,
	const std::string &hash);
void CloseExecutable(Handle handle);

} // namespace fgpl::os
