// Glaze with small documents.
#include "common.h"
#include <glaze/glaze.hpp>
#include "small.h"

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
  // Glaze gives the escapes back as they are then, so this would not be the same work.
  if (job.starts_with("parse_borrowed")) die("borrowed strings keep their escapes");
  if (job.ends_with("user")) return run<User>(argv[1], parse, argv[2], argv[3], std::atof(argv[4]));
  return run<Chat>(argv[1], parse, argv[2], argv[3], std::atof(argv[4]));
}
