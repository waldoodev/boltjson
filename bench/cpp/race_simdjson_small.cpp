// simdjson with small documents, read and written with reflection.
#include "common.h"
#include <simdjson.h>
#include "small.h"

template <class R> static inline auto must(R &&result) {
  auto copy = std::forward<R>(result);
  if (copy.error()) die("field");
  return copy.value_unsafe();
}

// Borrowed strings are not supported by the reflection code, so this version is written by hand, asking for the
// fields in file order (simdjson's best case).
static void read(simdjson::ondemand::document &doc, UserView &out) {
  auto object = must(doc.get_object());
  out.id = must(object.find_field("id").get_uint64());
  out.name = must(object.find_field("name").get_string());
  out.email = must(object.find_field("email").get_string());
  out.active = must(object.find_field("active").get_bool());
}

static void read(simdjson::ondemand::document &doc, ChatView &out) {
  auto object = must(doc.get_object());
  out.model = must(object.find_field("model").get_string());
  for (auto item : must(object.find_field("messages").get_array())) {
    auto message = must(item.get_object());
    MessageView view;
    view.role = must(message.find_field("role").get_string());
    view.content = must(message.find_field("content").get_string());
    out.messages.push_back(view);
  }
  out.temperature = must(object.find_field("temperature").get_double());
  out.max_tokens = must(object.find_field("max_tokens").get_uint64());
  out.stream = must(object.find_field("stream").get_bool());
}

template <class T> static int run_borrowed(const char *job, const char *who, const char *file, double ms) {
  std::string text = read_file(file);
  simdjson::padded_string padded(text);
  simdjson::ondemand::parser parser;
  race(job, who, text.size(), ms, [&] {
    simdjson::ondemand::document doc;
    if (parser.iterate(padded).get(doc)) die("iterate");
    T data;
    read(doc, data);
    keep(data);
  });
  return 0;
}

template <class T> static int run(const char *job, bool parse, const char *who, const char *file, double ms) {
  std::string text = read_file(file);
  simdjson::padded_string padded(text);
  simdjson::ondemand::parser parser;
  auto parse_it = [&] {
    simdjson::ondemand::document doc;
    if (parser.iterate(padded).get(doc)) die("iterate");
    T data;
    if (doc.get<T>().get(data)) die("get");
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
  if (job == "parse_borrowed_user") return run_borrowed<UserView>(argv[1], argv[2], argv[3], std::atof(argv[4]));
  if (job == "parse_borrowed_chat") return run_borrowed<ChatView>(argv[1], argv[2], argv[3], std::atof(argv[4]));
  if (job.ends_with("user")) return run<User>(argv[1], parse, argv[2], argv[3], std::atof(argv[4]));
  return run<Chat>(argv[1], parse, argv[2], argv[3], std::atof(argv[4]));
}
