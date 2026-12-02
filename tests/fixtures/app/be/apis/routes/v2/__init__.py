from fastapi import APIRouter
from .auth import router as auth_router
from .word import router as word_router

v2_router = APIRouter(prefix="/api/v2")
v2_router.include_router(auth_router)
v2_router.include_router(word_router)
