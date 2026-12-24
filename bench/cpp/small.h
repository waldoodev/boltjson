// Small documents: a user, and a question for a language model.
#pragma once
#include <cstdint>
#include <string>
#include <string_view>
#include <vector>

struct User {
  uint64_t id;
  std::string name;
  std::string email;
  bool active;
};

// The same with strings that belong to the document or the parser.
struct UserView {
  uint64_t id;
  std::string_view name;
  std::string_view email;
  bool active;
};
struct MessageView {
  std::string_view role;
  std::string_view content;
};
struct ChatView {
  std::string_view model;
  std::vector<MessageView> messages;
  double temperature;
  uint64_t max_tokens;
  bool stream;
};

struct Message {
  std::string role;
  std::string content;
};
struct Chat {
  std::string model;
  std::vector<Message> messages;
  double temperature;
  uint64_t max_tokens;
  bool stream;
};
