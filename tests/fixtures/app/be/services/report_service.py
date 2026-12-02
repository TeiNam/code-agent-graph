from services.base_service import BaseService
from services.auth_service import AuthService
import services.word_service as words


def summarize(rows):
    return len(rows)


class ReportService(BaseService):
    def __init__(self):
        self.auth = AuthService()

    def build(self, user_id, sink):
        me = self.auth.get_me(user_id)
        self.audit("build")
        sink.write(summarize(me))
        return me

    def audit(self, what):
        return super().audit(what)


def export_all(registry):
    registry.add(words)
