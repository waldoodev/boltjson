// simdjson with many numbers. Its reflection cannot read std::array, so reading is
// written by hand, asking for the fields in file order (its best case).
#include "common.h"
#include <simdjson.h>
#include "numbers.h"

template <class R> static inline auto must(R &&result) {
  auto copy = std::forward<R>(result);
  if (copy.error()) die("field");
  return copy.value_unsafe();
}

static void read(simdjson::ondemand::document &doc, Canada &out) {
  for (auto item : must(must(doc.find_field("features")).get_array())) {
    auto geometry = must(must(item.get_object()).find_field("geometry").get_object());
    Feature feature;
    for (auto lines : must(must(geometry.find_field("coordinates")).get_array())) {
      auto &line = feature.geometry.coordinates.emplace_back();
      for (auto pair : must(lines.get_array())) {
        std::array<double, 2> point;
        size_t count = 0;
        for (auto number : must(pair.get_array())) {
          if (count == 2) die("too many");
          point[count++] = must(number.get_double());
        }
        if (count != 2) die("too few");
        line.push_back(point);
      }
    }
    out.features.push_back(std::move(feature));
  }
}

static void read(simdjson::ondemand::document &doc, Vectors &out) {
  for (auto item : must(must(doc.find_field("data")).get_array())) {
    auto object = must(item.get_object());
    Embedding e;
    e.index = must(object.find_field("index").get_uint64());
    for (auto number : must(object.find_field("embedding").get_array()))
      e.embedding.push_back(float(must(number.get_double())));
    out.data.push_back(std::move(e));
  }
}

template <class T> static int run(const char *job, bool parse, const char *who, const char *file, double ms) {
  std::string text = read_file(file);
  simdjson::padded_string padded(text);
  simdjson::ondemand::parser parser;
  auto parse_it = [&] {
    simdjson::ondemand::document doc;
    if (parser.iterate(padded).get(doc)) die("iterate");
    T data;
    read(doc, data);
    keep(data);
    return data;
  };
  if (parse) {
    race(job, who, text.size(), ms, parse_it);
    return 0;
  }
  T data = parse_it();
  simdjson::builder::string_builder sb;
  auto write = [&] {
    sb.clear();
    simdjson::builder::append(sb, data);
    std::string_view out;
    if (sb.view().get(out)) die("view");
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
