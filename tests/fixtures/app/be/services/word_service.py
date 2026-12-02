from utils.db import Db


class WordService:
    def __init__(self):
        self.db = Db()

    def add(self, user_id, text):
        return self.db.insert("word", {"text": text, "user_id": user_id})

    def list_words(self, user_id):
        cond = {"user_id": user_id}
        return self.db.select("word", where=cond)

    def remove(self, word_id):
        return self.db.delete("word", where={"word_id": word_id})

    def log(self, items):
        return items.insert("not_a_table", {})
