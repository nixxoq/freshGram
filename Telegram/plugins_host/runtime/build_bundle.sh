#!/bin/bash
# Builds the Rust plugin runtime bundles on Rocky Linux 8 (glibc 2.28) in Docker.
set -euo pipefail

WASMTIME_VERSION=30.0.2
declare -A LOADER=(
	[x86_64]=ld-linux-x86-64.so.2
	[aarch64]=ld-linux-aarch64.so.1
)
declare -A RUST_TARGET=(
	[x86_64]=x86_64-unknown-linux-gnu
	[aarch64]=aarch64-unknown-linux-gnu
)
PYTHON_VERSION=3.14.7
PYTHON_ARCHIVE=python-${PYTHON_VERSION}-wasi_sdk-24.zip
PYTHON_SHA256=2e064d3fb8172471d39d741348efa722349c40b96301f69968dff714999c584b
HOST_VERSION=1
GLIBC_FLOOR=2.28
IMAGE=freshgram-plugin-host-builder

usage() {
	echo "usage: $0 <revision> [--arch x86_64|aarch64] [--min-revision N] [--out DIR] [--skip-tests]" >&2
	exit 2
}

[[ $# -ge 1 && $1 =~ ^[0-9]+$ ]] || usage
revision=$1
shift
min_revision=1
out=$HOME/freshgram-runtime
tests=1
arches=(x86_64 aarch64)
while [[ $# -gt 0 ]]; do
	case $1 in
		--arch) [[ ${2:-} == x86_64 || ${2:-} == aarch64 ]] || usage; arches=("$2"); shift 2 ;;
		--min-revision) min_revision=${2:?}; shift 2 ;;
		--out) out=${2:?}; shift 2 ;;
		--skip-tests) tests=0; shift ;;
		*) usage ;;
	esac
done
[[ $min_revision =~ ^[0-9]+$ && $min_revision -le $revision ]] || usage

here=$(cd "$(dirname "$0")" && pwd)
host_dir=$(dirname "$here")
telegram=$(dirname "$host_dir")
third_party=$host_dir/third_party
target=$out/rev-$revision

if [[ -e $target ]]; then
	echo "$target already exists, refusing to overwrite it" >&2
	exit 1
fi

fetch() {
	local url=$1 file=$2 sha=$3
	if [[ ! -f $file ]]; then
		echo "downloading $url"
		curl -fL --retry 3 -o "$file.part" "$url"
		mv "$file.part" "$file"
	fi
	if ! echo "$sha  $file" | sha256sum -c --quiet -; then
		echo "$file does not match the pinned SHA-256" >&2
		exit 1
	fi
}

build_dir() {
	[[ $1 == x86_64 ]] && echo "$host_dir/build-bundle" || echo "$host_dir/build-bundle-$1"
}

mkdir -p "$third_party/cpython-wasi"
fetch "https://github.com/brettcannon/cpython-wasi-build/releases/download/v$PYTHON_VERSION/$PYTHON_ARCHIVE" \
	"$third_party/cpython-wasi/$PYTHON_ARCHIVE" "$PYTHON_SHA256"
if [[ ! -f $third_party/cpython-wasi/python.wasm ]]; then
	unzip -q -o "$third_party/cpython-wasi/$PYTHON_ARCHIVE" -d "$third_party/cpython-wasi"
fi

docker build -q -t "$IMAGE" "$here" >/dev/null
in_docker() {
	local build=$1
	shift
	docker run --rm --security-opt seccomp=unconfined -u "$(id -u):$(id -g)" \
		-v "$telegram:/t:ro" -v "$build:/out" "$@"
}

build_tree() {
	local arch=$1 packages=$2 build rust_target strip_cmd extra_env
	build=$(build_dir "$arch")
	rust_target=${RUST_TARGET[$arch]}
	mkdir -p "$build"
	strip_cmd="strip"
	extra_env=""
	if [[ $arch == aarch64 ]]; then
		strip_cmd="llvm-strip"
		extra_env="CARGO_TARGET_AARCH64_UNKNOWN_LINUX_GNU_LINKER=clang CARGO_TARGET_AARCH64_UNKNOWN_LINUX_GNU_RUSTFLAGS='-C link-arg=--target=aarch64-linux-gnu -C link-arg=--sysroot=/sysroot/aarch64 -C link-arg=-fuse-ld=lld'"
	fi
	echo "building the $arch Rust host, log: $build/build.log"
	if ! in_docker "$build" "$IMAGE" bash -ec "
			source /opt/rh/gcc-toolset-13/enable
			export CARGO_TARGET_DIR=/out/target
			$extra_env cargo build --release --manifest-path /t/plugins_host/Cargo.toml --target $rust_target $packages
			if [[ -f /out/target/$rust_target/release/fgpl_plugin_host ]]; then
				$strip_cmd -o /out/fgpl_plugin_host.stripped /out/target/$rust_target/release/fgpl_plugin_host
			fi
			if [[ -f /out/target/$rust_target/release/fgpl_tool ]]; then
				cp /out/target/$rust_target/release/fgpl_tool /out/fgpl_tool
			fi" >"$build/build.log" 2>&1; then
		tail -30 "$build/build.log" >&2
		exit 1
	fi
}

test_tree() {
	local arch=$1 build
	build=$(build_dir "$arch")
	if [[ $arch == x86_64 ]]; then
		in_docker "$build" "$IMAGE" bash -ec "
			source /opt/rh/gcc-toolset-13/enable
			export CARGO_TARGET_DIR=/out/target
			cargo test --manifest-path /t/plugins_host/Cargo.toml --workspace"
	fi
}

check_host() {
	local arch=$1 host=$2 needed glibc
	needed=$(readelf -d "$host" | sed -n 's/.*Shared library: \[\(.*\)\]/\1/p')
	for library in $needed; do
		case $library in
			libc.so.6|libm.so.6|libpthread.so.0|libdl.so.2|"${LOADER[$arch]}") ;;
			*) echo "the $arch host needs $library, which is not part of glibc" >&2; exit 1 ;;
		esac
	done
	glibc=$(readelf -V "$host" | grep -o 'GLIBC_[0-9.]*' | sed 's/GLIBC_//' | sort -uV | tail -1)
	if [[ $(printf '%s\n%s\n' "$glibc" "$GLIBC_FLOOR" | sort -V | tail -1) != "$GLIBC_FLOOR" ]]; then
		echo "the $arch host needs glibc $glibc, newer than $GLIBC_FLOOR" >&2
		exit 1
	fi
	echo "$arch host: glibc $glibc+, libraries: $(echo $needed)"
}

if [[ " ${arches[*]} " == *" x86_64 "* ]]; then
	build_tree x86_64 "-p fgpl-host -p fgpl-tool"
else
	build_tree x86_64 "-p fgpl-tool"
fi
for arch in "${arches[@]}"; do
	[[ $arch == x86_64 ]] || build_tree "$arch" "-p fgpl-host"
	[[ $tests == 1 ]] && test_tree "$arch"
	check_host "$arch" "$(build_dir "$arch")/fgpl_plugin_host.stripped"
done

stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT
mkdir -p "$stage/common/python" "$stage/common/sdk"
cp "$third_party/cpython-wasi/python.wasm" "$stage/common/python/"
cp -r "$third_party/cpython-wasi/lib" "$stage/common/python/lib"
cp -r "$telegram/plugins_sdk/python/freshgram" "$stage/common/sdk/freshgram"
find "$stage" -name __pycache__ -prune -exec rm -rf {} +
find "$stage" -name '*.pyc' -delete

hash_of() {
	echo "sha256-$(sha256sum "$1" | cut -d' ' -f1 | xxd -r -p | base64)"
}

mkdir -p "$target"
bundles=""
posts=""
for arch in "${arches[@]}"; do
	platform=linux-$arch
	placeholder=POST_ID_$(echo "$arch" | tr '[:lower:]' '[:upper:]')
	cp -r "$stage/common" "$stage/$arch"
	install -m 755 "$(build_dir "$arch")/fgpl_plugin_host.stripped" "$stage/$arch/fgpl_plugin_host"
	chmod -R a+rX "$stage"
	in_docker "$(build_dir x86_64)" -v "$stage:/stage:ro" -v "$target:/target" "$IMAGE" \
		/out/fgpl_tool pack-runtime "/stage/$arch" "/target/runtime-$platform.zip" >/dev/null
	bundle=$target/runtime-$platform.zip
	entry="\"$platform\":{\"post\":$placeholder,\"sha256\":\"$(hash_of "$bundle")\",\"size\":$(stat -c %s "$bundle"),\"hostSha256\":\"$(hash_of "$stage/$arch/fgpl_plugin_host")\",\"pythonSha256\":\"$(hash_of "$stage/$arch/python/python.wasm")\"}"
	bundles=${bundles:+$bundles,}$entry
	posts="$posts
     $(basename "$bundle") -> $placeholder"
done

cat > "$target/runtime.unsigned.json" <<EOF
{"schema":1,"revision":$revision,"minRevision":$min_revision,"host":$HOST_VERSION,"wasmtime":"$WASMTIME_VERSION","python":"$PYTHON_VERSION","revoked":[],"bundles":{$bundles}}
EOF

cat <<EOF

Bundles and index: $target

Next:
  1. Post every bundle to @freshgram_runtime as a file and put its post id in place of its
     placeholder in $target/runtime.unsigned.json:$posts
  2. Sign the index with fgpl_tool sign-runtime.
  3. Post runtime.json to the channel as a file and pin that post.
EOF
