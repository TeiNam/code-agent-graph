from utils.db import Db


class AuthService:
    def __init__(self):
        self.db = Db()

    def get_me(self, user_id):
        return self.db.execute_raw_query(
            """
            SELECT user_id, nickname
            FROM user
            WHERE user_id = %s
            """,
            (user_id,),
        )
