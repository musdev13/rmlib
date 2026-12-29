package rml.ingame;

import java.util.List;
import java.util.Map;

/**
 * What the menu needs to know about the running game, and the only ways in which it changes it. {@link Adapter} has an
 * implementation for each group of versions. Everything is called on the game's thread.
 */
interface GameState {
    ItemData.Kind kind();

    /** Whether the player is in a world; everything below may only be asked then. */
    boolean inWorld() throws Exception;

    /** Whether the world is the player's own, in singleplayer. */
    boolean local() throws Exception;

    /** The chosen hotbar slot, 0 to 8. */
    int slot() throws Exception;

    /** The data of the held stack, or null for an empty hand. */
    Map<String, Object> held() throws Exception;

    /** How many of an item the player has. */
    int have(String id) throws Exception;

    /** SURVIVAL, CREATIVE, ...; null in versions without game modes. */
    String mode() throws Exception;

    /** Whether the server lets this player use a command such as "give"; null if it did not say. */
    Boolean may(String command) throws Exception;

    /** Stays the same object until the player leaves the server; null in singleplayer. */
    Object session() throws Exception;

    String player() throws Exception;

    /** The newest lines of the chat, newest first; empty where it cannot be read. */
    List<String> chat() throws Exception;

    /** What the game makes of this data: normalised, or a problem if it does not know the item. */
    Map<String, Object> normal(Map<String, Object> item) throws Exception;

    /** Puts the item into the chosen slot: in singleplayer in the world itself, else as the creative inventory does. */
    void set(int slot, Map<String, Object> item) throws Exception;

    /** The longest command, with its slash. */
    int longest() throws Exception;

    /** Sends a command as if the player had typed it. */
    void command(String line) throws Exception;
}
