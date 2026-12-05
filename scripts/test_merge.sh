#!/bin/bash

cargo build -q --bins
time ./target/debug/versatiles_glyphs merge -t ../versatiles-fonts/fonts/Noto\ Sans/Noto\ Sans\ *Regular.ttf >/dev/null
