@echo off
rem Builds the microphone filter with MinGW-w64 (MSYS2 UCRT64, g++ in PATH):
rem   bin\SoundpadImprovedApo.dll  the APO that audiodg.exe loads
rem   bin\test_apo.exe             the end-to-end test (run: bin\test_apo.exe bin)
rem Everything is linked statically: audiodg.exe cannot find MinGW's DLLs.
setlocal
cd /d "%~dp0"
if not exist bin mkdir bin
set FLAGS=-O2 -std=c++17 -Wall -Wextra -fstack-protector-strong -static -static-libgcc -static-libstdc++
rem RNNoise is C (third party: no warnings asked of it), written before C23.
for %%f in (celt_lpc denoise kiss_fft pitch rnn rnn_data) do (
  gcc -O2 -std=gnu11 -fstack-protector-strong -D_USE_MATH_DEFINES -Irnnoise -c rnnoise\%%f.c -o bin\%%f.o || exit /b 1
)
set OBJECTS=bin\celt_lpc.o bin\denoise.o bin\kiss_fft.o bin\pitch.o bin\rnn.o bin\rnn_data.o
g++ %FLAGS% -fno-exceptions -fno-rtti -shared -o bin\SoundpadImprovedApo.dll apo.cpp apo.def %OBJECTS% -lole32 -luuid -ladvapi32 || exit /b 1
g++ %FLAGS% -o bin\test_apo.exe test_apo.cpp -lole32 -luuid -ladvapi32 -lwinmm || exit /b 1
echo OK
