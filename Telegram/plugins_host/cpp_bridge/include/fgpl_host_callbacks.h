#pragma once

#include "rust/cxx.h"

#include <cstdint>
#include <memory>

namespace fgpl {
struct ManagerServices;
} // namespace fgpl

namespace fgpl::ffi {

class HostCallbacks {
public:
	explicit HostCallbacks(std::shared_ptr<fgpl::ManagerServices> services);
	~HostCallbacks();

	[[nodiscard]] rust::Vec<uint8_t> on_data_op(
		rust::Str account,
		rust::Str op,
		rust::Slice<const uint8_t> args_cbor) const;
	[[nodiscard]] rust::Vec<uint8_t> on_transport_op(
		rust::Str plugin,
		rust::Str account,
		rust::Str op,
		rust::Slice<const uint8_t> args_cbor) const;
	[[nodiscard]] bool on_ui_op(
		rust::Str plugin,
		rust::Str account,
		rust::Str kind,
		rust::Slice<const uint8_t> payload_cbor) const;
	void on_stopped(rust::Str plugin, rust::Str account) const;

private:
	std::shared_ptr<fgpl::ManagerServices> _services;
};

} // namespace fgpl::ffi
