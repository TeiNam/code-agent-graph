from fastapi import APIRouter
from services.word_service import WordService

router = APIRouter(prefix="/words")


@router.get("")
async def list_words():
    return WordService().list_words(1)


@router.post("/{word_id}/stream")
async def stream_word(word_id: int):
    return WordService().list_words(word_id)


@router.delete("/{word_id}")
async def delete_word(word_id: int):
    return WordService().remove(word_id)


@router.get("/export")
async def export_words():
    return []
