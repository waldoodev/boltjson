// Glaze with many numbers.
#include "common.h"
#include <glaze/glaze.hpp>
#include "numbers.h"

template <class T> static int run(const char *job, bool parse, const char *who, const char *file, double ms) {
  std::string text = read_file(file);
  auto parse_it = [&] {
    T data;
    if (glz::read<glz::opts{.error_on_unknown_keys = false}>(data, text)) die("read");
    keep(data);
    return data;
  };
  if (parse) {
    race(job, who, text.size(), ms, parse_it);
    return 0;
  }
  T data = parse_it();
  std::string out;
  auto write = [&] {
    if (glz::write_json(data, out)) die("write");
    keep(out);
    return out.size();
  };
  race(job, who, write(), ms, write);
  return 0;
}

int main(int argc, char **argv) {
  if (argc < 5) die("usage: job contender file ms");
  std::string job = argv[1];
  bool parse = job.starts_with("parse");
  if (job.ends_with("canada")) return run<Canada>(argv[1], parse, argv[2], argv[3], std::atof(argv[4]));
  return run<Vectors>(argv[1], parse, argv[2], argv[3], std::atof(argv[4]));
}
