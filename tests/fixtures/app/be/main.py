from fastapi import FastAPI
from apis.routes.v2 import v2_router

app = FastAPI()
app.include_router(v2_router)
