Name:       sailfish-assistant
Summary:    Local assistant core, plugin runtime and CLI for Sailfish OS
Version:    0.1.0
Release:    7
Group:      Applications/System
License:    MIT
URL:        https://github.com/boshtannik/sailfish-assistant
Source0:    %{name}-%{version}.tar.bz2
BuildRequires: rust
BuildRequires: cargo

%global debug_package %{nil}
%global __strip /bin/true

%description
Headless local assistant core for Sailfish OS: text-first conversation
core, local/OpenAI-compatible model adapters, timers (Sailfish timed
backend), Jolla Notes SQLite database, WASM/native MCP plugin runtime, package
validation and management CLI. No graphical user interface is included.

%prep
%setup -q -n %{name}-%{version}

%build
echo "sailfish-assistant: MBUILD_MODE=${MBUILD_MODE:-release}"
export SB2_RUST_TARGET_TRIPLE=aarch64-unknown-linux-gnu
export CC_aarch64_unknown_linux_gnu=aarch64-meego-linux-gnu-gcc
export CXX_aarch64_unknown_linux_gnu=aarch64-meego-linux-gnu-g++
export AR_aarch64_unknown_linux_gnu=aarch64-meego-linux-gnu-ar
export CARGO_TARGET_DIR=/home/mersdk/cargo-cache/cargo/release
export RUSTFLAGS="-Clink-arg=-Wl,-z,relro,-z,now -Ccodegen-units=1"
cargo build --release -p assistant-cli --bin assistant-cli -j 1

%install
install -Dm755 /home/mersdk/cargo-cache/cargo/release/aarch64-unknown-linux-gnu/release/assistant-cli \
  %{buildroot}%{_bindir}/sailfish-assistant
install -Dm644 README.md %{buildroot}%{_datadir}/doc/%{name}/README.md
install -Dm644 docs/contracts/0.1.md %{buildroot}%{_datadir}/doc/%{name}/MCP_CONTRACT_0.1.md

%files
%{_bindir}/sailfish-assistant
%{_datadir}/doc/%{name}/README.md
%{_datadir}/doc/%{name}/MCP_CONTRACT_0.1.md

%changelog
* Tue Dec 29 2026 boshtannik <boshtannik@gmail.com> - 0.1.0-1
- Initial headless CLI package for Sailfish OS
