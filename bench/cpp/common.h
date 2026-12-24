// Shared timing and file code for the C++ rivals.
// Usage of every racer: <exe> <job> <contender> <file> <milliseconds>
// Prints: job <tab> contender <tab> bytes <tab> best_ns <tab> median_ns
#pragma once
#include <algorithm>
#include <chrono>
#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <fstream>
#include <iterator>
#include <memory>
#include <string>
#include <vector>

inline std::string read_file(const char *path) {
  std::ifstream in(path, std::ios::binary);
  if (!in) {
    std::fprintf(stderr, "cannot open %s\n", path);
    std::exit(2);
  }
  return std::string(std::istreambuf_iterator<char>(in), {});
}

// The same 64 documents as in race-rust: the tweets of one in a new order each
// time, so that no processor can remember what comes next.
template <class Pointers, class Data> std::vector<Pointers> shuffled(const Data &data) {
  using Pointer = typename decltype(Pointers::statuses)::value_type;
  std::vector<Pointer> tweets;
  for (auto &status : data.statuses)
    tweets.push_back(std::make_shared<typename Pointer::element_type>(status));
  uint64_t seed = 1;
  std::vector<Pointers> documents(64);
  for (auto &document : documents)
    for (size_t i = 0; i < tweets.size(); ++i) {
      seed = seed * 0x5851F42D4C957F2Dull + 0x14057B7EF767814Full;
      document.statuses.push_back(tweets[(seed >> 33) % tweets.size()]);
    }
  return documents;
}

inline double now_ns() {
  using namespace std::chrono;
  return double(duration_cast<nanoseconds>(steady_clock::now().time_since_epoch()).count());
}

template <class T> inline void keep(T const &value) {
  asm volatile("" : : "r,m"(value) : "memory");
}

template <class F>
inline void race(const char *job, const char *name, size_t bytes, double ms, F &&f) {
  // From a process that has next to no other memory, Windows takes back every larger block that is
  // freed, and the next document has to pay for getting it again. No real program is that small.
  static std::vector<std::string> other(320, std::string(100'000, 'x'));
  keep(other);
  // Warm up, and find how many rounds make one sample of about 100 microseconds.
  double start = now_ns();
  size_t warm = 0;
  while (now_ns() - start < 60e6) {
    f();
    ++warm;
  }
  double each = (now_ns() - start) / double(warm);
  size_t batch = std::max<size_t>(1, size_t(100e3 / each));
  std::vector<double> samples;
  double end = now_ns() + ms * 1e6;
  do {
    double a = now_ns();
    for (size_t i = 0; i < batch; ++i) f();
    double b = now_ns();
    samples.push_back((b - a) / double(batch));
  } while (now_ns() < end || samples.size() < 5);
  std::sort(samples.begin(), samples.end());
  std::printf("%s\t%s\t%zu\t%.1f\t%.1f\n", job, name, bytes, samples.front(),
              samples[samples.size() / 2]);
}

inline bool is(const char *a, const char *b) { return std::strcmp(a, b) == 0; }

[[noreturn]] inline void die(const char *what) {
  std::fprintf(stderr, "FAILED: %s\n", what);
  std::exit(3);
}
