# The app side of the plugins: Rust staticlib (`fgpl-app-bridge`) + thin C++20 cxx adapter.
# WHY: the Mac App Store and Microsoft Store builds cannot start a downloaded executable.
if (build_macstore OR build_winstore)
	return()
endif()

find_program(FGPL_CARGO_EXECUTABLE cargo REQUIRED)

set(fgpl_workspace ${CMAKE_CURRENT_LIST_DIR})
set(fgpl_bridge_dir ${CMAKE_CURRENT_LIST_DIR}/cpp_bridge)
set(fgpl_cxx_dir ${CMAKE_CURRENT_BINARY_DIR}/fgpl_cxx)
set(fgpl_cargo_target_dir ${CMAKE_CURRENT_BINARY_DIR}/fgpl_cargo_target)

if (CMAKE_BUILD_TYPE STREQUAL "Debug")
	set(fgpl_cargo_flags "")
	set(fgpl_cargo_profile "debug")
else()
	set(fgpl_cargo_flags "--release")
	set(fgpl_cargo_profile "release")
endif()

if (WIN32)
	set(fgpl_rust_lib ${fgpl_cargo_target_dir}/${fgpl_cargo_profile}/fgpl_app.lib)
else()
	set(fgpl_rust_lib ${fgpl_cargo_target_dir}/${fgpl_cargo_profile}/libfgpl_app.a)
endif()

set(fgpl_cxx_header ${fgpl_cxx_dir}/fgpl_bridge.h)
set(fgpl_cxx_source ${fgpl_cxx_dir}/fgpl_bridge.cc)

file(GLOB_RECURSE fgpl_rust_sources CONFIGURE_DEPENDS
	${fgpl_workspace}/Cargo.toml
	${fgpl_workspace}/crates/fgpl-cbor/src/*.rs
	${fgpl_workspace}/crates/fgpl-sys/src/*.rs
	${fgpl_workspace}/crates/fgpl-core/src/*.rs
	${fgpl_workspace}/crates/fgpl-app-bridge/src/*.rs
	${fgpl_workspace}/crates/fgpl-app-bridge/build.rs)

# WHY: Telegram compiles its own SQLite (`ayu/libs/sqlite/sqlite3.c`), so `--no-default-features`
# keeps rusqlite from bundling a duplicate copy of sqlite3_* symbols.
add_custom_command(
	OUTPUT ${fgpl_rust_lib} ${fgpl_cxx_header} ${fgpl_cxx_source}
	COMMAND ${CMAKE_COMMAND} -E make_directory ${fgpl_cxx_dir}
	COMMAND ${CMAKE_COMMAND} -E env
		FGPL_CXX_OUT_DIR=${fgpl_cxx_dir}
		CARGO_TARGET_DIR=${fgpl_cargo_target_dir}
		${FGPL_CARGO_EXECUTABLE} build
			--manifest-path ${fgpl_workspace}/Cargo.toml
			-p fgpl-app-bridge
			--no-default-features
			${fgpl_cargo_flags}
	DEPENDS ${fgpl_rust_sources}
	COMMENT "Building Rust fgpl-app-bridge static library"
	VERBATIM)

add_custom_target(fgpl_app_rust DEPENDS ${fgpl_rust_lib} ${fgpl_cxx_header} ${fgpl_cxx_source})

add_library(fgpl_app STATIC
	${fgpl_bridge_dir}/src/bridge_adapter.cpp
	${fgpl_cxx_source})
add_library(tdesktop::fgpl_app ALIAS fgpl_app)
add_dependencies(fgpl_app fgpl_app_rust)
init_target(fgpl_app)

target_include_directories(fgpl_app
PUBLIC
	${fgpl_bridge_dir}/include
PRIVATE
	${fgpl_cxx_dir})

target_link_libraries(fgpl_app PUBLIC ${fgpl_rust_lib})
if (WIN32)
	target_link_libraries(fgpl_app PUBLIC bcrypt advapi32 userenv ws2_32 ntdll)
elseif (APPLE)
	target_link_libraries(fgpl_app PUBLIC "-framework Security" "-framework CoreFoundation")
else()
	target_link_libraries(fgpl_app PUBLIC pthread dl m)
endif()
