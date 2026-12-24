// Glaze, called the way simdjson's chart calls it.
#include "common.h"
#include <glaze/glaze.hpp>
#include "twitter_data.h"

struct Shuffled {
  std::vector<std::shared_ptr<Status>> statuses;
};

int main(int argc, char **argv) {
  if (argc < 5) die("usage: job contender file ms");
  const char *job = argv[1], *who = argv[2];
  double ms = std::atof(argv[4]);
  std::string text = read_file(argv[3]);

  if (is(job, "parse")) {
    race(job, who, text.size(), ms, [&] {
      TwitterData data;
      if (glz::read<glz::opts{.error_on_unknown_keys = false}>(data, text)) die("read");
      keep(data);
    });
    return 0;
  }

  TwitterData data;
  if (glz::read<glz::opts{.error_on_unknown_keys = false}>(data, text)) die("read");
  std::string first;
  if (glz::write_json(data, first)) die("write");
  if (is(job, "dump")) {
    std::fwrite(first.data(), 1, first.size(), stdout);
  } else if (is(job, "write")) {
    race(job, who, first.size(), ms, [&] {
      std::string out;
      if (glz::write_json(data, out)) die("write");
      if (out.size() != first.size()) die("size");
      keep(out);
    });
  } else if (is(job, "write_reuse")) {
    std::string out;
    race(job, who, first.size(), ms, [&] {
      if (glz::write_json(data, out)) die("write");
      if (out.size() != first.size()) die("size");
      keep(out);
    });
  } else if (is(job, "write_mixed")) {
    auto documents = shuffled<Shuffled>(data);
    std::string out;
    size_t next = 0, size = 0;
    auto write = [&] {
      if (glz::write_json(documents[next++ % documents.size()], out)) die("write");
      keep(out);
      return out.size();
    };
    for (size_t i = 0; i < documents.size(); ++i) size += write();
    race(job, who, size / documents.size(), ms, write);
  }
}
