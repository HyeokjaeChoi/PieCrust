: "${S6:?set S6 to a directory that holds the Quint tools}"
export QUINT_HOME=$S6/tools/quint-home
export PATH=$S6/tools/quint/node_modules/.bin:$PATH
# `rustup run` is not enough: cargo would find Homebrew's rustc first on PATH.
export PATH=$(dirname "$(rustup which --toolchain 1.100.1 rustc)"):$PATH
