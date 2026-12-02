from fastapi import APIRouter
from services.auth_service import AuthService

router = APIRouter(
    prefix="/auth",
    tags=["auth"],
)


@router.get(
    "/me",
    summary="내 정보",
)
async def get_me():
    return AuthService().get_me(1)
