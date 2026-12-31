Name:       sailfish-assistant
Summary:    Local assistant app and CLI for Sailfish OS
Version:    0.1.0
Release:    107
Group:      Applications/System
License:    MIT
URL:        https://github.com/boshtannik/sailfish-assistant
Source0:    %{name}-%{version}.tar.bz2
Requires:   sailfishsilica-qt5 >= 0.10.9
Requires:   qt5-qtmultimedia
BuildRequires: rust
BuildRequires: cargo
BuildRequires: pkgconfig(Qt5Core)
BuildRequires: pkgconfig(Qt5Qml)
BuildRequires: pkgconfig(Qt5Quick)
BuildRequires: pkgconfig(sailfishapp)

%global debug_package %{nil}
%global __strip /bin/true

%description
Fully local assistant for Sailfish OS: Sailfish Silica chat app plus the
headless CLI/core, local/OpenAI-compatible model adapters, timers (Sailfish
timed backend), Jolla Notes SQLite database, and WASM/native MCP plugin
runtime.

%prep
%setup -q -n %{name}-%{version}

%build
echo "sailfish-assistant: MBUILD_MODE=${MBUILD_MODE:-release}"
export SB2_RUST_TARGET_TRIPLE=aarch64-unknown-linux-gnu
export CC_aarch64_unknown_linux_gnu=aarch64-meego-linux-gnu-gcc
export CXX_aarch64_unknown_linux_gnu=aarch64-meego-linux-gnu-g++
export AR_aarch64_unknown_linux_gnu=aarch64-meego-linux-gnu-ar
export QMAKE=/usr/lib64/qt5/bin/qmake
export CARGO_TARGET_DIR=/home/mersdk/cargo-cache/cargo/release
export RUSTFLAGS="-Clink-arg=-Wl,-z,relro,-z,now -Clink-arg=-Wl,--export-dynamic-symbol=main -Ccodegen-units=1"
cargo build --release -p assistant-cli --bin assistant-cli -j 2
cargo build --release -p assistant-extensions --bin rulesc -j 2
cargo build --manifest-path gui/Cargo.toml --release -j 2

# whisper-cli (STT) with the --audio-ctx patch for faster short recordings.
cd third_party/whisper.cpp
make -j1 \
  UNAME_M=generic \
  CC=aarch64-meego-linux-gnu-gcc CXX=aarch64-meego-linux-gnu-g++ \
  AR=aarch64-meego-linux-gnu-ar \
  main || true
test -x main
ls -l main

%install
install -Dm755 /home/mersdk/cargo-cache/cargo/release/aarch64-unknown-linux-gnu/release/assistant-cli \
  %{buildroot}%{_bindir}/sailfish-assistant
install -Dm755 /home/mersdk/cargo-cache/cargo/release/aarch64-unknown-linux-gnu/release/rulesc \
  %{buildroot}%{_bindir}/rulesc
install -Dm755 /home/mersdk/cargo-cache/cargo/release/aarch64-unknown-linux-gnu/release/harbour-sailfish-assistant \
  %{buildroot}%{_bindir}/harbour-sailfish-assistant
for size in 86x86 108x108 128x128 172x172; do
  install -Dm644 icons/$size/harbour-sailfish-assistant.png \
    %{buildroot}%{_datadir}/icons/hicolor/$size/apps/harbour-sailfish-assistant.png
done
install -Dm755 third_party/whisper.cpp/main \
  %{buildroot}%{_libexecdir}/harbour-sailfish-assistant/whisper-cli
mkdir -p %{buildroot}%{_libexecdir}/harbour-sailfish-assistant/piper
cp -a /home/mersdk/cargo-cache/piper-aarch64/piper/. \
  %{buildroot}%{_libexecdir}/harbour-sailfish-assistant/piper/
install -Dm644 harbour-sailfish-assistant.desktop \
  %{buildroot}%{_datadir}/applications/harbour-sailfish-assistant.desktop
install -d %{buildroot}%{_datadir}/harbour-sailfish-assistant
cp -r qml %{buildroot}%{_datadir}/harbour-sailfish-assistant/qml
ln -s %{_datadir}/icons/hicolor/172x172/apps/harbour-sailfish-assistant.png \
  %{buildroot}%{_datadir}/harbour-sailfish-assistant/icon.png
desktop-file-install --delete-original \
  --dir %{buildroot}%{_datadir}/applications \
  %{buildroot}%{_datadir}/applications/harbour-sailfish-assistant.desktop
install -Dm644 README.md %{buildroot}%{_datadir}/doc/%{name}/README.md
install -Dm644 docs/contracts/0.1.md %{buildroot}%{_datadir}/doc/%{name}/MCP_CONTRACT_0.1.md
install -Dm644 docs/RULES_LANGUAGE.md %{buildroot}%{_datadir}/doc/%{name}/RULES_LANGUAGE.md
install -Dm644 docs/LANGUAGE_NOTEBOOK.md %{buildroot}%{_datadir}/doc/%{name}/LANGUAGE_NOTEBOOK.md

%check
if nm -D /home/mersdk/cargo-cache/cargo/release/aarch64-unknown-linux-gnu/release/harbour-sailfish-assistant | grep " T main$" > /dev/null; then
  echo "GUI main symbol exists"
else
  echo "GUI main symbol is missing"
  exit 1
fi

%files
%defattr(-,root,root,-)
%{_bindir}/sailfish-assistant
%{_bindir}/rulesc
%{_bindir}/harbour-sailfish-assistant
%{_datadir}/harbour-sailfish-assistant/qml
%{_datadir}/harbour-sailfish-assistant/icon.png
%{_libexecdir}/harbour-sailfish-assistant
%{_datadir}/applications/harbour-sailfish-assistant.desktop
%{_datadir}/icons/hicolor/86x86/apps/harbour-sailfish-assistant.png
%{_datadir}/icons/hicolor/108x108/apps/harbour-sailfish-assistant.png
%{_datadir}/icons/hicolor/128x128/apps/harbour-sailfish-assistant.png
%{_datadir}/icons/hicolor/172x172/apps/harbour-sailfish-assistant.png
%{_datadir}/doc/%{name}/README.md
%{_datadir}/doc/%{name}/MCP_CONTRACT_0.1.md
%{_datadir}/doc/%{name}/RULES_LANGUAGE.md
%{_datadir}/doc/%{name}/LANGUAGE_NOTEBOOK.md

%changelog
* Thu Dec 31 2026 boshtannik <boshtannik@gmail.com> - 0.1.0-107
- Sailfish Silica GUI app, launcher icon and desktop entry; Jolla Notes backend
* Tue Dec 29 2026 boshtannik <boshtannik@gmail.com> - 0.1.0-1
- Initial headless CLI package for Sailfish OS
