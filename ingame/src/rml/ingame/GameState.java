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

    /** Whether this version has the slot, as {@link Slots} numbers them. */
    boolean has(int slot);

    /** The data of the stack in a slot, or null if it is empty. */
    Map<String, Object> get(int slot) throws Exception;

    /** How much wear this item takes; 0 if it does not wear. */
    int durability(Map<String, Object> item);

    /** How many of this item fit in one stack; 64 where the version does not say. */
    default int maxStack(Map<String, Object> item) { return 64; }

    /** Stays the same object while the player is in one world. */
    Object world() throws Exception;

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

    /**
     * Writes slots: in singleplayer in the world itself, else as the creative inventory does. The change is marked
     * done when that has happened, with a problem if it could not be.
     */
    void change(Change change) throws Exception;

    /** The longest command, with its slash. */
    int longest() throws Exception;

    /** Where the player's feet are; null if that cannot be read. */
    double[] position() throws Exception;

    /** A name for the world or server, to keep things per place. */
    String place() throws Exception;

    /** The game's own main object. */
    Object game() throws Exception;

    /** Sends a command as if the player had typed it. */
    void command(String line) throws Exception;
}
