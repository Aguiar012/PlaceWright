// What Luau's code generator offers in C++ alone and `mlua` does not bind: one store of
// the processor's code for every Luau state of the program, so that a state on another
// thread makes what the scripts' own state then takes. See `src/runtime/native`.

#include <cstdint>
#include <cstring>
#include <exception>

#include "Luau/CodeGen.h"
#include "lstate.h"
#include "lua.h"
#include "lualib.h"

using namespace Luau::CodeGen;

namespace
{

ModuleId named(const uint8_t* id)
{
    ModuleId module;
    memcpy(module.data(), id, module.size());
    return module;
}

} // namespace

extern "C"
{

// The store. It is never taken away: a state may outlive whoever made it. Null where no code
// can be made.
void* placewright_codegen_store() noexcept
{
    try
    {
        return isSupported() ? createSharedCodeGenContext().release() : nullptr;
    }
    catch (const std::exception&)
    {
        return nullptr;
    }
}

// Has a new state take its code from the store.
void placewright_codegen_join(lua_State* L, void* store) noexcept
{
    create(L, static_cast<SharedCodeGenContext*>(store));
}

// A state that only makes code, or null.
lua_State* placewright_codegen_maker(void* store) noexcept
{
    lua_State* L = luaL_newstate();
    if (L)
        create(L, static_cast<SharedCodeGenContext*>(store));
    return L;
}

// Makes the code of every function of a chunk of bytecode, under its name in the store. The
// state keeps the chunk, and the store the code for as long as a state has the chunk.
// Whether there is any.
bool placewright_codegen_make(lua_State* L, const uint8_t* id, const char* bytecode, size_t size) noexcept
{
    try
    {
        if (!lua_checkstack(L, 4) || luau_load(L, "=code", bytecode, size, 0) != 0)
        {
            lua_settop(L, 0);
            return false;
        }
        CompilationStats stats;
        CompilationResult result = compile(named(id), L, -1, CompilationOptions{}, &stats);
        bool made = result.result == CodeGenCompilationResult::Success && stats.functionsBound > 0;
        if (made)
            lua_ref(L, -1);
        lua_settop(L, 0);
        return made;
    }
    catch (const std::exception&)
    {
        lua_settop(L, 0);
        return false;
    }
}

// Gives the functions of the chunk on top of the stack the code that was made under that
// name of the same bytecode. None of them may have code yet. How many were given it.
uint32_t placewright_codegen_take(lua_State* L, const uint8_t* id) noexcept
{
    CompilationStats stats;
    try
    {
        (void)compile(named(id), L, -1, CompilationOptions{}, &stats);
    }
    catch (const std::exception&)
    {
        // The rest is interpreted.
    }
    return stats.functionsBound;
}

}
