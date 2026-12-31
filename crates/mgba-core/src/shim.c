/* The few things that `lib.rs` asks of mGBA. Ours: it calls mGBA and has nothing of its source. */
#include <mgba/core/core.h>
#include <mgba/core/log.h>
#include <mgba/core/serialize.h>
#include <mgba-util/audio-buffer.h>
#include <mgba-util/memory.h>
#include <mgba-util/vfs.h>

struct Game {
	struct mCore* core;
	/* What the game has saved, as the file of an emulator would have it. */
	struct VFile* save;
	bool (*close)(struct VFile*);
};

static void say_nothing(struct mLogger* logger, int category, enum mLogLevel level, const char* format, va_list args) {
	(void) logger;
	(void) category;
	(void) level;
	(void) format;
	(void) args;
}

static struct mLogger silent = { .log = say_nothing };

void game_setup(void) {
	mLogSetDefaultLogger(&silent);
}

/* mGBA writes the clock of a cartridge into the save just before it closes that, which is when it is to be read. */
static bool stay_open(struct VFile* file) {
	(void) file;
	return true;
}

void game_close(struct Game* game) {
	mCoreConfigDeinit(&game->core->config);
	game->core->deinit(game->core);
	if (game->save) {
		game->close(game->save);
	}
	free(game);
}

/* `rom` and `pixels` outlive the game. */
struct Game* game_open(const void* rom, size_t size, const void* save, size_t saved, mColor* pixels, size_t stride, size_t frames) {
	struct VFile* file = VFileFromConstMemory(rom, size);
	if (!file) {
		return NULL;
	}
	struct mCore* core = mCoreFindVF(file);
	if (!core) {
		file->close(file);
		return NULL;
	}
	struct Game* game = calloc(1, sizeof(*game));
	if (!game || !core->init(core)) {
		free(game);
		file->close(file);
		return NULL;
	}
	game->core = core;
	mCoreInitConfig(core, NULL);
	core->setVideoBuffer(core, pixels, stride);
	core->setAudioBufferSize(core, frames);
	if (!core->loadROM(core, file)) {
		game_close(game);
		return NULL;
	}
	game->save = VFileMemChunk(save, saved);
	game->close = game->save->close;
	game->save->close = stay_open;
	core->loadSave(core, game->save);
	core->reset(core);
	return game;
}

/* Writes what is left to write into the save. The game does not go on after it. */
void game_end(struct Game* game) {
	game->core->unloadROM(game->core);
}

void game_frame(struct Game* game, uint32_t keys) {
	game->core->setKeys(game->core, keys);
	game->core->runFrame(game->core);
}

void game_size(struct Game* game, unsigned* width, unsigned* height) {
	game->core->currentVideoSize(game->core, width, height);
}

int game_is_gba(struct Game* game) {
	return game->core->platform(game->core) == mPLATFORM_GBA;
}

unsigned game_rate(struct Game* game) {
	return game->core->audioSampleRate(game->core);
}

size_t game_sound(struct Game* game, int16_t* to, size_t frames) {
	return mAudioBufferRead(game->core->getAudioBuffer(game->core), to, frames);
}

size_t game_saved(struct Game* game, void* to, size_t room) {
	size_t size = game->save->size(game->save);
	if (to && size <= room) {
		game->save->seek(game->save, 0, SEEK_SET);
		game->save->read(game->save, to, size);
	}
	return size;
}

/* The moment, with the save in it. `give` gets it once. */
int game_moment(struct Game* game, void (*give)(void*, const void*, size_t), void* context) {
	struct VFile* file = VFileMemChunk(NULL, 0);
	int ok = file && mCoreSaveStateNamed(game->core, file, SAVESTATE_SAVEDATA);
	if (ok) {
		size_t size = file->size(file);
		void* all = file->map(file, size, MAP_READ);
		give(context, all, size);
		file->unmap(file, all, size);
	}
	if (file) {
		file->close(file);
	}
	return ok;
}

int game_go_to(struct Game* game, const void* moment, size_t size, int with_save) {
	struct VFile* file = VFileFromConstMemory(moment, size);
	if (!file) {
		return 0;
	}
	/* Of a moment that it refuses, as one of another game, mGBA takes the save all the same. So it is asked first. */
	void* state = mCoreExtractState(game->core, file, NULL);
	int ok = state && game->core->loadState(game->core, state);
	if (state) {
		mappedMemoryFree(state, game->core->stateSize(game->core));
	}
	ok = ok && mCoreLoadStateNamed(game->core, file, with_save ? SAVESTATE_SAVEDATA : 0);
	file->close(file);
	if (ok) {
		/* What was to be heard belongs to where it was. */
		mAudioBufferClear(game->core->getAudioBuffer(game->core));
	}
	return ok;
}
